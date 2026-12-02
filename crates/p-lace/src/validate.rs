//! Where strings from outside enter: checked once here (README, "Strings from outside"). Errors name the member and
//! never the value.

use std::collections::BTreeMap;

use p_ermit::text;
use serde_json::Value;

use crate::error::Refusal;
use crate::model::{ResourceDef, SOURCE_UI};

// ASSUMED, for the owner to confirm (SPEC names none of these bounds; README demands limits): every bound and the
// login/group charset of this module are one set of proposals, kept here so that changing them touches nothing else.
/// Most sharees of one reservation.
pub const MAX_SHAREES: usize = 32;
/// Longest `purpose`, in characters.
pub const MAX_PURPOSE: usize = 200;
/// Longest `note`, in characters.
pub const MAX_NOTE: usize = 200;
/// Longest `name`, in characters.
pub const MAX_NAME: usize = 100;
/// Longest login or group name, in characters.
pub const MAX_ACCOUNT: usize = 64;
/// Most labels, links, groups of one kind per resource.
pub const MAX_ITEMS: usize = 32;
/// Longest label key, in characters.
pub const MAX_LABEL_KEY: usize = 63;
/// Longest label value, link title, in characters.
pub const MAX_LABEL_VALUE: usize = 200;
/// Longest link template, in characters.
pub const MAX_URL: usize = 2000;
/// Most facts of one status source.
pub const MAX_FACTS: usize = 16;
/// Most places of one resource.
pub const MAX_CAPACITY: u32 = 1000;
/// Deepest nesting in `attributes` and capability settings.
pub const MAX_DEPTH: usize = 8;

/// `[a-zA-Z_][a-zA-Z0-9_]*`, at most 63 characters.
fn is_prometheus_label(s: &str) -> bool {
    s.len() <= MAX_LABEL_KEY
        && s.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Text with no control character and no bidirectional mark, at most `max` characters.
pub(crate) fn plain(s: &str, member: &'static str, max: usize) -> Result<(), Refusal> {
    if text::check(s).is_err() {
        return Err(Refusal::invalid(member, "contains a control character or a bidirectional mark"));
    }
    if s.chars().count() > max {
        return Err(Refusal::invalid(member, "is too long"));
    }
    Ok(())
}

/// Like [`plain`] but at least one character.
pub(crate) fn plain_nonempty(s: &str, member: &'static str, max: usize) -> Result<(), Refusal> {
    if s.is_empty() {
        return Err(Refusal::invalid(member, "is empty"));
    }
    plain(s, member, max)
}

/// `[a-z0-9][a-z0-9._-]{0,62}`: resource ids and kinds.
pub(crate) fn word(s: &str, member: &'static str) -> Result<(), Refusal> {
    let mut chars = s.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'));
    if first_ok && rest_ok && s.len() <= 63 {
        Ok(())
    } else {
        Err(Refusal::invalid(member, "does not match [a-z0-9][a-z0-9._-]{0,62}"))
    }
}

/// A group name, or a login read back from place's own records: 1-64 characters, nothing that [`plain`] refuses, no
/// whitespace, none of `, : /`. (The group charset is a proposal; the SPEC names none.)
pub fn account(s: &str, member: &'static str) -> Result<(), Refusal> {
    plain_nonempty(s, member, MAX_ACCOUNT)?;
    if s.chars().any(|c| c.is_whitespace() || matches!(c, ',' | ':' | '/')) {
        return Err(Refusal::invalid(member, "contains whitespace, ',', ':' or '/'"));
    }
    Ok(())
}

/// A login: a person's name, `p_ermit::text::is_login` (`doc/approval-formats.md`, section 2). Every login that enters
/// place passes this; group names keep [`account`].
pub fn login(s: &str, member: &'static str) -> Result<(), Refusal> {
    if !p_ermit::text::is_login(s) {
        return Err(Refusal::invalid(
            member,
            "is not a login: 1 to 32 characters [a-z_][a-z0-9_-], the first not a digit or '-'",
        ));
    }
    Ok(())
}

fn accounts(list: &[String], member: &'static str) -> Result<(), Refusal> {
    if list.len() > MAX_ITEMS {
        return Err(Refusal::invalid(member, "has too many entries"));
    }
    list.iter().try_for_each(|s| account(s, member))
}

/// Every string in a JSON value is plain text, nesting is bounded.
pub(crate) fn value(v: &Value, member: &'static str, depth: usize) -> Result<(), Refusal> {
    if depth > MAX_DEPTH {
        return Err(Refusal::invalid(member, "is nested too deeply"));
    }
    match v {
        Value::String(s) => plain(s, member, 10_000),
        Value::Array(a) => a.iter().try_for_each(|x| value(x, member, depth + 1)),
        Value::Object(o) => o.iter().try_for_each(|(k, x)| {
            plain(k, member, 1_000)?;
            value(x, member, depth + 1)
        }),
        _ => Ok(()),
    }
}

fn map_values(m: &BTreeMap<String, Value>, member: &'static str) -> Result<(), Refusal> {
    m.iter().try_for_each(|(k, v)| {
        plain_nonempty(k, member, MAX_LABEL_KEY)?;
        value(v, member, 1)
    })
}

/// Check a resource definition. `capabilities` must name `notice` or one of `adapters`, each with an object. Link
/// templates and capability settings schemas are the import's business (later step) and are not interpreted here.
pub fn resource_def(def: &ResourceDef, adapters: &dyn Fn(&str) -> bool) -> Result<(), Refusal> {
    word(&def.id, "id")?;
    word(&def.kind, "kind")?;
    if let Some(n) = &def.name {
        plain_nonempty(n, "name", MAX_NAME)?;
    }
    if def.labels.len() > MAX_ITEMS {
        return Err(Refusal::invalid("labels", "has too many entries"));
    }
    for (k, v) in &def.labels {
        plain_nonempty(k, "labels", MAX_LABEL_KEY)?;
        plain(v, "labels", MAX_LABEL_VALUE)?;
    }
    map_values(&def.attributes, "attributes")?;
    if def.links.len() > MAX_ITEMS {
        return Err(Refusal::invalid("links", "has too many entries"));
    }
    for l in &def.links {
        plain_nonempty(&l.title, "links", MAX_LABEL_VALUE)?;
        plain_nonempty(&l.url, "links", MAX_URL)?;
        crate::links::check_syntax(&l.url).map_err(|why| Refusal::invalid("links", why))?;
    }
    if let Some(s) = &def.status {
        plain_nonempty(&s.query, "status", MAX_URL)?;
        crate::links::check_syntax(&s.query).map_err(|why| Refusal::invalid("status", why))?;
        if s.facts.len() > MAX_FACTS {
            return Err(Refusal::invalid("status", "has too many facts"));
        }
        for (k, f) in &s.facts {
            plain_nonempty(k, "status", MAX_LABEL_KEY)?;
            plain_nonempty(f.query(), "status", MAX_URL)?;
            crate::links::check_syntax(f.query()).map_err(|why| Refusal::invalid("status", why))?;
            if let crate::model::Fact::Label(l) = f
                && !is_prometheus_label(&l.label)
            {
                return Err(Refusal::invalid("status", "a fact's label is not a Prometheus label name"));
            }
        }
    }
    accounts(&def.reserve_groups, "reserve_groups")?;
    accounts(&def.admin_groups, "admin_groups")?;
    if def.capacity == 0 || def.capacity > MAX_CAPACITY {
        return Err(Refusal::invalid("capacity", "is outside 1..=1000"));
    }
    for (name, settings) in &def.capabilities {
        word(name, "capabilities")?;
        if name != "notice" && !adapters(name) {
            return Err(Refusal::invalid("capabilities", "names a capability that is neither notice nor an adapter"));
        }
        if !settings.is_object() {
            return Err(Refusal::invalid("capabilities", "settings are not an object"));
        }
        value(settings, "capabilities", 1)?;
        if name == "notice" {
            notice_settings(settings)?;
        }
    }
    Ok(())
}

/// A source name an import may use: a word that is not `ui`.
pub fn import_source(s: &str) -> Result<(), Refusal> {
    word(s, "source")?;
    if s == SOURCE_UI {
        return Err(Refusal::invalid("source", "is reserved"));
    }
    Ok(())
}

/// The settings of the built-in `notice` capability: `mode` (`warn` or `enforce`, default `warn`) and `exempt_groups`
/// (group names). Unknown keys are refused. (The SPEC gives no schema; this is the assumed one.)
pub fn notice_settings(settings: &Value) -> Result<(), Refusal> {
    let Some(o) = settings.as_object() else {
        return Err(Refusal::invalid("capabilities", "notice settings are not an object"));
    };
    for (k, v) in o {
        match (k.as_str(), v) {
            ("mode", Value::String(m)) if m == "warn" || m == "enforce" => {}
            ("exempt_groups", Value::Array(a)) if a.len() <= MAX_ITEMS => {
                for g in a {
                    let Some(g) = g.as_str() else {
                        return Err(Refusal::invalid("capabilities", "notice exempt_groups holds a non-text entry"));
                    };
                    account(g, "capabilities")?;
                }
            }
            _ => {
                return Err(Refusal::invalid(
                    "capabilities",
                    "notice settings: unknown key, or a value that is not allowed",
                ));
            }
        }
    }
    Ok(())
}
