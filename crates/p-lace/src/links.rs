//! Link templates (SPEC 3.4): `minijinja` templates over `id`, `kind`, `name`, `labels` and `attributes`, whose every
//! inserted value is **percent-encoded** (the auto-escape of this template kind, applied by the formatter, whatever
//! filter the template uses: `|safe` does not lift it), so a label cannot break out of its query parameter. The
//! result must be an `http` or `https` URL, else the link is dropped and the import reports it.
//!
//! Two failures, two outcomes (SPEC 4: "checked first ... templates", and 3.4: "the link is dropped"):
//! - a template that does not **parse** is refused when the resource is defined ([`check_syntax`], called by
//!   `validate::resource_def` and `Config::check`);
//! - a template that parses but does not render (an unknown name) or renders to something that is not an `http(s)` URL is
//!   **dropped** when links are rendered ([`render_links`]) and reported by the import (`Plan::dropped_links`).
//!
//! The stored definition keeps every link as given, so that importing the same file twice is no change.
//! Errors never carry the template's or the value's text.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use minijinja::{AutoEscape, Environment, Error, ErrorKind, Output, State, UndefinedBehavior, Value};
use p_ermit::text;
use serde::{Deserialize, Serialize};

use crate::model::ResourceDef;

/// The longest URL a link may render to, in bytes.
pub const MAX_URL_BYTES: usize = 2000;

/// What one template may do before it is stopped (minijinja's fuel: instructions executed).
pub const FUEL: u64 = 5_000;

/// A link ready to be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownLink {
    /// Shown text.
    pub title: String,
    /// The rendered `http(s)` URL.
    pub url: String,
}

/// A link that was dropped, and why (a fixed phrase, never a value).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DroppedLink {
    /// The link's title, escaped and cut (it came from outside).
    pub title: String,
    /// Why (a fixed phrase).
    pub why: String,
}

/// The links of a resource: what is shown, what was dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct LinkSet {
    /// The links to show: the resource's own first, then the server-wide ones of its kind.
    pub shown: Vec<ShownLink>,
    /// The links that could not be shown.
    pub dropped: Vec<DroppedLink>,
}

/// `[links.<kind>]`: kind to (title to template).
pub type KindLinks = BTreeMap<String, BTreeMap<String, String>>;

fn encode(out: &mut Output<'_>, s: &str) -> std::fmt::Result {
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.write_char(char::from(b))?;
        } else {
            write!(out, "%{b:02X}")?;
        }
    }
    Ok(())
}

fn format_value(out: &mut Output<'_>, _state: &State<'_, '_>, value: &Value) -> Result<(), Error> {
    // Every value, whatever it is and whether it was marked safe, goes out percent-encoded.
    encode(out, &value.to_string()).map_err(|_| Error::new(ErrorKind::WriteFailure, "output"))
}

fn environment() -> Environment<'static> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.set_auto_escape_callback(|_| AutoEscape::Custom("url"));
    env.set_formatter(format_value);
    env.set_fuel(Some(FUEL));
    env
}

/// Whether `src` is a template that parses.
///
/// # Errors
/// A fixed phrase.
pub fn check_syntax(src: &str) -> Result<(), &'static str> {
    if src.is_empty() || src.len() > MAX_URL_BYTES {
        return Err("a template is empty or too long");
    }
    environment().template_from_str(src).map(drop).map_err(|_| "a template does not parse")
}

/// An `http(s)` URL with a host, no control, bidirectional or white-space character, at most [`MAX_URL_BYTES`].
fn check_url(url: &str) -> Result<(), &'static str> {
    if url.len() > MAX_URL_BYTES {
        return Err("the URL is too long");
    }
    if text::check(url).is_err() || url.chars().any(char::is_whitespace) {
        return Err("the URL has a control character, a bidirectional mark or white space");
    }
    let rest = ["http://", "https://"]
        .iter()
        .find_map(|p| url.get(..p.len()).filter(|s| s.eq_ignore_ascii_case(p)).map(|_| &url[p.len()..]));
    match rest {
        Some(r) if r.chars().next().is_some_and(|c| !matches!(c, '/' | '?' | '#')) => Ok(()),
        Some(_) => Err("the URL has no host"),
        None => Err("the URL is not http or https"),
    }
}

fn render_one(env: &Environment<'_>, template: &str, context: &Value) -> Result<String, &'static str> {
    let url = env.render_str(template, context).map_err(|e| match e.kind() {
        ErrorKind::SyntaxError => "the template does not parse",
        ErrorKind::UndefinedError => "the template names something the resource does not have",
        ErrorKind::OutOfFuel => "the template is too complex",
        _ => "the template could not be rendered",
    })?;
    check_url(&url)?;
    Ok(url)
}

fn context(def: &ResourceDef) -> Value {
    let name = def.name.as_deref().unwrap_or(&def.id);
    Value::from_serialize(serde_json::json!({
        "id": def.id, "kind": def.kind, "name": name, "labels": def.labels, "attributes": def.attributes,
    }))
}

/// The longest PromQL query a status template may render to, in bytes.
pub const MAX_QUERY_BYTES: usize = 4096;

/// A value inside a double-quoted PromQL string: `\`, `"` and line feed escaped, every other control character as `\xHH`.
/// `'` and `` ` `` are refused: a template may have put the value into a single-quoted or a raw string, where no escape
/// of a double-quoted one holds.
fn promql_escape(out: &mut Output<'_>, s: &str) -> Result<(), Error> {
    let write = |e: std::fmt::Error| Error::new(ErrorKind::WriteFailure, e.to_string());
    for c in s.chars() {
        match c {
            '\'' | '`' => return Err(Error::new(ErrorKind::InvalidOperation, "a quote that no PromQL escape holds")),
            '\\' => out.write_str("\\\\").map_err(write)?,
            '"' => out.write_str("\\\"").map_err(write)?,
            '\n' => out.write_str("\\n").map_err(write)?,
            c if c.is_control() && c.is_ascii() => write!(out, "\\x{:02x}", u32::from(c)).map_err(write)?,
            c => out.write_char(c).map_err(write)?,
        }
    }
    Ok(())
}

fn format_promql(out: &mut Output<'_>, _state: &State<'_, '_>, value: &Value) -> Result<(), Error> {
    promql_escape(out, &value.to_string())
}

fn promql_environment() -> Environment<'static> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.set_auto_escape_callback(|_| AutoEscape::Custom("promql"));
    env.set_formatter(format_promql);
    env.set_fuel(Some(FUEL));
    env
}

/// A status query of `def` (SPEC 3.4, 9): `template` over the same names as a link, every inserted value escaped for a
/// PromQL double-quoted string, whatever filter the template uses.
///
/// # Errors
/// A fixed phrase: the template does not render, a value holds `'` or `` ` ``, or the query is longer than
/// [`MAX_QUERY_BYTES`].
pub fn render_query(template: &str, def: &ResourceDef) -> Result<String, &'static str> {
    let query = promql_environment().render_str(template, context(def)).map_err(|e| match e.kind() {
        ErrorKind::UndefinedError => "the query names something the resource does not have",
        ErrorKind::OutOfFuel => "the query is too complex",
        ErrorKind::InvalidOperation => "a value holds a quote that no PromQL escape holds",
        _ => "the query could not be rendered",
    })?;
    if query.is_empty() || query.len() > MAX_QUERY_BYTES {
        return Err("the query is empty or too long");
    }
    Ok(query)
}

/// The links of `def`: its own, then those of `kind_links` for its kind, each rendered over `id`, `kind`, `name`,
/// `labels` and `attributes`; a link that cannot be shown is in `dropped`. Nothing is refused here.
#[must_use]
pub fn render_links(def: &ResourceDef, kind_links: &KindLinks) -> LinkSet {
    let env = environment();
    let context = context(def);
    let own = def.links.iter().map(|l| (l.title.as_str(), l.url.as_str()));
    let of_kind = kind_links.get(&def.kind).into_iter().flatten().map(|(t, u)| (t.as_str(), u.as_str()));
    let mut set = LinkSet::default();
    for (title, template) in own.chain(of_kind) {
        match render_one(&env, template, &context) {
            Ok(url) => set.shown.push(ShownLink { title: title.to_owned(), url }),
            Err(why) => {
                set.dropped.push(DroppedLink { title: text::escape_clipped(title, 64).text, why: why.to_owned() })
            }
        }
    }
    set
}
