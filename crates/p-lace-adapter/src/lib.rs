#![forbid(unsafe_code)]
//! The adapter contract of place (`crates/p-lace/SPEC.md`, section 7): an adapter is a program the core runs once per
//! question, with the verb as its last argument, one JSON object on standard input, one on standard output and an exit
//! code. This crate is the one reading and writing of those objects, for both sides:
//!
//! - the adapter's: [`read_call`], [`Describe::check_params`] and [`Answer`], which writes by the text rule of
//!   `p_ermit::text` and writes nothing when a string breaks it;
//! - the core's: [`read_describe`], [`read_status`], [`read_act`], [`read_message`]. What an adapter sends is outside
//!   text: a string that breaks the rule is made visible ([`clean`]), the second line behind the adapter's writer.
//!
//! No error here repeats a value that was read: it names a member or a path.

use std::fmt;

mod answer;
mod call;
mod choices;
mod describe;
mod reply;
mod schema;

pub use answer::{Answer, AnswerError};
pub use call::{Call, CallError, Caller, EventName, Reservation, Resource, Sharee, Verb, read_call};
pub use choices::{ChoiceSource, concerned};
pub use describe::{Action, Describe, FieldType, Rating, Requires, ResultKind, Schemas, StatusField, read_describe};
pub use reply::{ActReply, StatusReply, clean, read_act, read_message, read_reconcile, read_status};
pub use schema::{Schema, SchemaError, params_from_strings};

/// The one `schema_version`, in every object in and out.
pub const SCHEMA_VERSION: u32 = 1;

/// Exit code: done.
pub const EXIT_DONE: u8 = 0;
/// Exit code: refused; standard output is `{"message": ...}`, shown to the caller as the reason. Without it the core
/// reads a failure.
pub const EXIT_REFUSED: u8 = 1;
/// Exit code: the adapter cannot reach its target now; to be tried again.
pub const EXIT_UNREACHABLE: u8 = 2;
/// The exit code [`Answer::failed`] uses; any code but 0, 1 and 2 means the same.
pub const EXIT_FAILED: u8 = 3;

/// Most bytes of an adapter's standard output.
pub const MAX_STDOUT: usize = 1024 * 1024;
/// Most bytes of a call on standard input. ASSUMED (SPEC 7 names no limit): a resource with every place taken and
/// shared fits several times.
pub const MAX_STDIN: usize = 4 * 1024 * 1024;
/// Most characters of a refusal's message that are kept.
pub const MAX_MESSAGE_CHARS: usize = 500;

/// What is wrong with something read: the member or path, and why. Never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    /// The member, as a path.
    pub member: String,
    /// What is wrong with it.
    pub why: &'static str,
}

impl Wrong {
    pub(crate) fn new(member: impl Into<String>, why: &'static str) -> Self {
        Self { member: member.into(), why }
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.member, self.why)
    }
}

impl std::error::Error for Wrong {}
