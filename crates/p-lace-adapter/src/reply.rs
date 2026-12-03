//! The core's side: what an adapter answered, read strictly. What an adapter sends is text from outside: a string that
//! breaks the text rule is made visible here ([`clean`]) where it is text for people, and refused where it is used (a
//! URL, a login).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::{Action, Describe, FieldType, MAX_MESSAGE_CHARS, ResultKind, SCHEMA_VERSION, StatusField, Wrong};

// ASSUMED (SPEC 7 names no limit).
const MAX_FIELD_CHARS: usize = 500;
const MAX_URL_BYTES: usize = 4096;
const MAX_RESULT_CHARS: usize = 16 * 1024;
const MAX_LOGIN_CHARS: usize = 64;
const MAX_LOGINS: usize = 32;

/// `s` if it keeps the text rule, else `s` with every offending character made visible.
#[must_use]
pub fn clean(s: &str) -> String {
    if p_ermit::text::check(s).is_ok() { s.to_owned() } else { p_ermit::text::escape(s).text }
}

fn clipped(s: &str, max: usize) -> String {
    clean(s).chars().take(max).collect()
}

/// Whether every key and string in `v` keeps the text rule.
pub(crate) fn keeps_the_rule(v: &Value) -> bool {
    let ok = |s: &str| p_ermit::text::check(s).is_ok();
    match v {
        Value::String(s) => ok(s),
        Value::Array(a) => a.iter().all(keeps_the_rule),
        Value::Object(o) => o.iter().all(|(k, x)| ok(k) && keeps_the_rule(x)),
        _ => true,
    }
}

fn is_web_url(s: &str) -> bool {
    s.len() <= MAX_URL_BYTES
        && (s.starts_with("https://") || s.starts_with("http://"))
        && !s.contains(char::is_whitespace)
        && p_ermit::text::check(s).is_ok()
}

fn object(stdout: &[u8]) -> Result<Map<String, Value>, Wrong> {
    let v =
        p_ermit::json::parse_slice(stdout).map_err(|e| Wrong::new(e.to_string(), "the answer is not strict JSON"))?;
    let Value::Object(o) = v else { return Err(Wrong::new("answer", "is not an object")) };
    if o.get("schema_version").and_then(Value::as_u64) != Some(u64::from(SCHEMA_VERSION)) {
        return Err(Wrong::new("schema_version", "is not 1"));
    }
    Ok(o)
}

fn only(o: &Map<String, Value>, known: &[&str]) -> Result<(), Wrong> {
    if o.keys().any(|k| k != "schema_version" && !known.contains(&k.as_str())) {
        return Err(Wrong::new("answer", "has a member that is not known"));
    }
    Ok(())
}

/// A `status` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReply {
    /// Name to value as shown; a declared field that is absent or `null` is unknown and not here.
    pub fields: BTreeMap<String, String>,
    /// Something is running or in use on the target.
    pub in_use: bool,
    /// Whom the target shows who holds no reservation (drift).
    pub foreign_holder: Option<String>,
    /// How the target is not as the call's reservations ask; `None` when it is.
    pub differs: Option<String>,
}

fn field(f: &StatusField, v: &Value) -> Result<String, Wrong> {
    let wrong = || Wrong::new(format!("fields.{}", f.name), "is not of the field's type");
    Ok(match (f.kind, v) {
        (FieldType::Bool, Value::Bool(b)) => b.to_string(),
        (FieldType::Number, Value::Number(n)) => n.to_string(),
        (FieldType::Text, Value::String(s)) => clipped(s, MAX_FIELD_CHARS),
        (FieldType::Timestamp, Value::String(s)) => s.parse::<jiff::Timestamp>().map_err(|_| wrong())?.to_string(),
        (FieldType::Url, Value::String(s)) if is_web_url(s) => s.clone(),
        (FieldType::Enum, Value::String(s)) if f.values.contains(s) => s.clone(),
        _ => return Err(wrong()),
    })
}

/// Read a `status` answer against the description.
///
/// # Errors
/// Not strict JSON, a field that is not declared or not of its type, or a member that is wrong.
pub fn read_status(stdout: &[u8], d: &Describe) -> Result<StatusReply, Wrong> {
    let o = object(stdout)?;
    only(&o, &["fields", "in_use", "foreign_holder", "differs"])?;
    let Some(Value::Object(given)) = o.get("fields") else { return Err(Wrong::new("fields", "is not an object")) };
    let mut fields = BTreeMap::new();
    for (name, v) in given {
        let f = d.status.iter().find(|f| f.name == *name).ok_or(Wrong::new("fields", "has an undeclared field"))?;
        if !v.is_null() {
            fields.insert(name.clone(), field(f, v)?);
        }
    }
    let Some(Value::Bool(in_use)) = o.get("in_use") else { return Err(Wrong::new("in_use", "is not true or false")) };
    let foreign_holder = match o.get("foreign_holder") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(clipped(s, MAX_LOGIN_CHARS)),
        Some(_) => return Err(Wrong::new("foreign_holder", "is neither a login nor null")),
    };
    // Required: an answer without it must not read as "the target matches".
    let differs = match o.get("differs") {
        Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(clipped(s, MAX_MESSAGE_CHARS)),
        _ => return Err(Wrong::new("differs", "is neither a text nor null")),
    };
    Ok(StatusReply { fields, in_use: *in_use, foreign_holder, differs })
}

/// An `act` answer.
#[derive(Clone, PartialEq, Eq)]
pub struct ActReply {
    /// The result; `None` for an action of kind `none`.
    pub result: Option<String>,
    /// Accounts to record on the reservation (not yet checked against the login rule).
    pub reservation_logins: Vec<String>,
}

// A result may be a bearer secret: it is in no debug line.
impl std::fmt::Debug for ActReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActReply").field("reservation_logins", &self.reservation_logins).finish_non_exhaustive()
    }
}

/// Read an `act` answer of `action`.
///
/// # Errors
/// Not strict JSON, a result that is not of the action's kind, or a member that is wrong.
pub fn read_act(stdout: &[u8], action: &Action) -> Result<ActReply, Wrong> {
    let o = object(stdout)?;
    only(&o, &["result", "reservation_logins"])?;
    let wrong = Wrong::new("result", "is not of the action's result kind");
    let result = match (action.result, o.get("result")) {
        (ResultKind::None, None | Some(Value::Null)) => None,
        (ResultKind::Text, Some(Value::String(s))) => Some(clipped(s, MAX_RESULT_CHARS)),
        (ResultKind::Url | ResultKind::SecretUrl, Some(Value::String(s))) if is_web_url(s) => Some(s.clone()),
        _ => return Err(wrong),
    };
    let reservation_logins = match o.get("reservation_logins") {
        None => Vec::new(),
        Some(v) => serde_json::from_value::<Vec<String>>(v.clone())
            .ok()
            .filter(|l| l.len() <= MAX_LOGINS)
            .ok_or(Wrong::new("reservation_logins", "is not a short list of logins"))?,
    };
    Ok(ActReply { result, reservation_logins })
}

/// Read a `reconcile` answer: an object of `schema_version` 1 and nothing else.
///
/// # Errors
/// Not that.
pub fn read_reconcile(stdout: &[u8]) -> Result<(), Wrong> {
    only(&object(stdout)?, &[])
}

/// The reason of an answer with exit 1 or 2, made fit to show; `None` if there is none to read.
#[must_use]
pub fn read_message(stdout: &[u8]) -> Option<String> {
    let o = object(stdout).ok()?;
    o.get("message").and_then(Value::as_str).map(|s| clipped(s, MAX_MESSAGE_CHARS))
}
