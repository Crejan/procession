//! Refusals and errors of the core. A refusal names the member and what was wrong, from a fixed text: it never holds
//! (and so never repeats) a value that came from outside.

use std::fmt;

/// The closed list of refusal codes (SPEC 11.1; `unknown-reservation` and `unknown-person` are proposed additions
/// to it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Code {
    /// Taken by someone else on an exclusive resource, or the person already holds a place of it.
    Held,
    /// A resource with capacity above 1 has no place left.
    Full,
    /// The caller may not do this.
    NotAllowed,
    /// The resource is retired and takes no new reservation.
    Retired,
    /// No such resource.
    UnknownResource,
    /// No such open reservation.
    UnknownReservation,
    /// A person the server has never seen.
    UnknownPerson,
    /// The request itself is wrong (a field).
    Invalid,
    /// An adapter refused, with its reason.
    AdapterRefused,
    /// An adapter could not do it.
    AdapterFailed,
}

impl Code {
    /// The code as the API writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Code::Held => "held",
            Code::Full => "full",
            Code::NotAllowed => "not-allowed",
            Code::Retired => "retired",
            Code::UnknownResource => "unknown-resource",
            Code::UnknownReservation => "unknown-reservation",
            Code::UnknownPerson => "unknown-person",
            Code::Invalid => "invalid",
            Code::AdapterRefused => "adapter-refused",
            Code::AdapterFailed => "adapter-failed",
        }
    }
}

/// One refusal: a code, the member it is about and a fixed reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    /// Why, in a word the API can switch on.
    pub code: Code,
    /// The member or argument concerned.
    pub member: &'static str,
    /// What was wrong, never the offending value.
    pub why: &'static str,
}

impl Refusal {
    /// A refusal.
    #[must_use]
    pub const fn new(code: Code, member: &'static str, why: &'static str) -> Self {
        Self { code, member, why }
    }

    /// An `invalid` refusal.
    #[must_use]
    pub const fn invalid(member: &'static str, why: &'static str) -> Self {
        Self::new(Code::Invalid, member, why)
    }

    /// A `not-allowed` refusal.
    #[must_use]
    pub const fn not_allowed(why: &'static str) -> Self {
        Self::new(Code::NotAllowed, "caller", why)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.code.as_str(), self.member, self.why)
    }
}

impl std::error::Error for Refusal {}

/// A refusal, or a failure of the store itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The rules say no.
    Refused(Refusal),
    /// The rules say no, about one item of a larger request (an import): `at` says where, as `resources[3]` and the
    /// item's id escaped and cut by `p_ermit::text`, never a value that was not checked first.
    RefusedAt {
        /// Where.
        at: String,
        /// What.
        refusal: Refusal,
    },
    /// An adapter did not do what was asked. The message is the adapter's reason (made fit to show) or place's words
    /// about its failure.
    Adapter {
        /// It said no, rather than failed.
        refused: bool,
        /// Why.
        message: String,
    },
    /// The store failed (the database); the register is unchanged.
    Storage(String),
}

impl Error {
    /// The refusal code, if this is a refusal.
    #[must_use]
    pub fn code(&self) -> Option<Code> {
        match self {
            Error::Refused(r) | Error::RefusedAt { refusal: r, .. } => Some(r.code),
            Error::Adapter { refused: true, .. } => Some(Code::AdapterRefused),
            Error::Adapter { refused: false, .. } => Some(Code::AdapterFailed),
            Error::Storage(_) => None,
        }
    }
}

impl From<Refusal> for Error {
    fn from(r: Refusal) -> Self {
        Error::Refused(r)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(r) => r.fmt(f),
            Error::RefusedAt { at, refusal } => write!(f, "{refusal} (at {at})"),
            Error::Adapter { message, .. } => write!(f, "adapter: {message}"),
            Error::Storage(m) => write!(f, "storage: {m}"),
        }
    }
}

impl std::error::Error for Error {}

/// Result of a core operation.
pub type Result<T> = std::result::Result<T, Error>;
