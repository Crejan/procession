//! The answer an adapter writes (SPEC 7.2): one JSON object on standard output and an exit code. Every key and string
//! is checked by the text rule of `p_ermit::text`; if one breaks it, nothing is written. An adapter that passes on text
//! it did not write (a host's message, a session name) escapes it first (`p_ermit::text::escape`).

use std::fmt;
use std::io::Write;
use std::process::ExitCode;

use serde_json::{Map, Value, json};

use crate::{Describe, EXIT_DONE, EXIT_FAILED, EXIT_REFUSED, EXIT_UNREACHABLE, MAX_STDOUT, SCHEMA_VERSION};

/// Why an answer was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerError {
    /// A string or key breaks the text rule; the path names it (escaped).
    Text(String),
    /// Not an object, or a `schema_version` of its own that is not this one.
    Shape,
    /// More than [`MAX_STDOUT`] bytes.
    TooLarge,
}

impl fmt::Display for AnswerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnswerError::Text(path) => write!(f, "the answer breaks the text rule at {path}"),
            AnswerError::Shape => f.write_str("the answer is not an object of schema_version 1"),
            AnswerError::TooLarge => f.write_str("the answer is too large"),
        }
    }
}

impl std::error::Error for AnswerError {}

/// What an adapter says and the code it exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The exit code.
    pub code: u8,
    /// Standard output.
    pub stdout: Vec<u8>,
    /// Standard error (the log's, never the caller's).
    pub stderr: String,
}

fn first_break(v: &Value, path: &str) -> Option<String> {
    let bad = |s: &str| p_ermit::text::check(s).is_err();
    match v {
        Value::String(s) => bad(s).then(|| path.to_owned()),
        Value::Array(a) => a.iter().enumerate().find_map(|(i, x)| first_break(x, &format!("{path}[{i}]"))),
        Value::Object(o) => o.iter().find_map(|(k, x)| {
            let here = format!("{path}.{}", p_ermit::text::escape_clipped(k, 64).text);
            if bad(k) { Some(here) } else { first_break(x, &here) }
        }),
        _ => None,
    }
}

fn written(code: u8, object: Value) -> Result<Answer, AnswerError> {
    let Value::Object(mut o) = object else { return Err(AnswerError::Shape) };
    match o.get("schema_version") {
        None => {
            o.insert("schema_version".to_owned(), SCHEMA_VERSION.into());
        }
        Some(v) if v.as_u64() == Some(u64::from(SCHEMA_VERSION)) => {}
        Some(_) => return Err(AnswerError::Shape),
    }
    let object = Value::Object(o);
    if let Some(path) = first_break(&object, "$") {
        return Err(AnswerError::Text(path));
    }
    let stdout = object.to_string().into_bytes();
    if stdout.len() > MAX_STDOUT {
        return Err(AnswerError::TooLarge);
    }
    Ok(Answer { code, stdout, stderr: String::new() })
}

fn message(code: u8, text: &str) -> Result<Answer, AnswerError> {
    written(code, json!({"message": text}))
}

impl Answer {
    /// Exit 0 with this object (`schema_version` is added).
    ///
    /// # Errors
    /// See [`AnswerError`]; nothing is written then.
    pub fn try_done(object: Value) -> Result<Self, AnswerError> {
        written(EXIT_DONE, object)
    }

    /// Exit 0 with this object; an object that cannot be written is a failure that says why on standard error.
    #[must_use]
    pub fn done(object: Value) -> Self {
        Self::try_done(object).unwrap_or_else(|e| Self::failed(&e.to_string()))
    }

    /// The answer to `describe`.
    #[must_use]
    pub fn describe(d: &Describe) -> Self {
        serde_json::to_value(d).map_or_else(|_| Self::failed("the description cannot be written"), Self::done)
    }

    /// The answer to `status`: fields by name, whether the resource is in use, a holder the adapter sees on the target
    /// who holds no reservation, and how the target is not as the call's reservations ask (`None`: it is, which is when
    /// a `reconcile` with the same input would have nothing to do).
    #[must_use]
    pub fn status(
        fields: Map<String, Value>,
        in_use: bool,
        foreign_holder: Option<&str>,
        differs: Option<&str>,
    ) -> Self {
        Self::done(json!({"fields": fields, "in_use": in_use, "foreign_holder": foreign_holder, "differs": differs}))
    }

    /// The answer to `act`: the result by the action's kind (`Value::Null` for `none`), and accounts to record on the
    /// reservation.
    #[must_use]
    pub fn acted(result: Value, reservation_logins: &[&str]) -> Self {
        let mut o = Map::new();
        o.insert("result".to_owned(), result);
        if !reservation_logins.is_empty() {
            o.insert("reservation_logins".to_owned(), json!(reservation_logins));
        }
        Self::done(Value::Object(o))
    }

    /// The answer to `reconcile`: the target is as the register asks, as far as the adapter may make it.
    #[must_use]
    pub fn reconciled() -> Self {
        Self::done(json!({}))
    }

    /// Exit 1: refused, with the reason the caller is shown.
    ///
    /// # Errors
    /// See [`AnswerError`]; nothing is written then.
    pub fn try_refused(reason: &str) -> Result<Self, AnswerError> {
        message(EXIT_REFUSED, reason)
    }

    /// As [`Answer::try_refused`]; a reason that cannot be written is a failure that says why on standard error.
    #[must_use]
    pub fn refused(reason: &str) -> Self {
        Self::try_refused(reason).unwrap_or_else(|e| Self::failed(&e.to_string()))
    }

    /// Exit 2: the target cannot be reached now.
    ///
    /// # Errors
    /// See [`AnswerError`]; nothing is written then.
    pub fn try_unreachable(reason: &str) -> Result<Self, AnswerError> {
        message(EXIT_UNREACHABLE, reason)
    }

    /// As [`Answer::try_unreachable`]; a reason that cannot be written is a failure that says why on standard error.
    #[must_use]
    pub fn unreachable(reason: &str) -> Self {
        Self::try_unreachable(reason).unwrap_or_else(|e| Self::failed(&e.to_string()))
    }

    /// A failure: nothing on standard output, the reason on standard error.
    #[must_use]
    pub fn failed(why: &str) -> Self {
        Answer { code: EXIT_FAILED, stdout: Vec::new(), stderr: p_ermit::text::escape(why).text }
    }

    /// Write it out and give the code to exit with, as a number.
    #[must_use]
    pub fn write_out(self) -> u8 {
        if !self.stderr.is_empty() {
            let _ = writeln!(std::io::stderr(), "{}", self.stderr);
        }
        let mut out = std::io::stdout();
        if out.write_all(&self.stdout).and_then(|()| out.flush()).is_err() {
            return EXIT_FAILED;
        }
        self.code
    }

    /// [`Answer::write_out`], for `main` to return.
    #[must_use]
    pub fn emit(self) -> ExitCode {
        ExitCode::from(self.write_out())
    }
}
