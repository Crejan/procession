//! What a delegation narrows parameters to (`SPEC.md`, section 4, "Narrowings"): exact values and patterns for a
//! position that a service's verified entry marks narrowable. The person writes them at `agents start` by tool and
//! position name; they are part of the grant, and the name is resolved to a place at every request.

use std::collections::BTreeMap;

use p_act::Narrowable;
use p_act::pattern::{Bounds, WholeValue};
use serde::{Deserialize, Serialize};

use crate::delegations::DelegatedService;
use crate::known_services::Unplaced;

/// How a value narrows. The order of the variants is that of their words (`doc/approval-formats.md`, section 3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    /// The value itself, byte for byte.
    Exact,
    /// A pattern in the `regex` crate's syntax that holds the whole value.
    Pattern,
}

impl Form {
    /// The word in files and in the grant's bytes.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Pattern => "pattern",
        }
    }
}

/// One exact value or pattern of one position. The order of the fields is the order of the grant's bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Narrowing {
    /// The service's host.
    pub host: String,
    /// The service's name.
    pub name: String,
    /// The action, in the call's words.
    pub action: String,
    /// The position's name, as the service's entry has it.
    pub position: String,
    /// Exact value or pattern.
    pub form: Form,
    /// The value or the pattern's text, as the person gave it.
    pub value: String,
}

impl Narrowing {
    /// Whether it is for the service `name` on `host`.
    #[must_use]
    pub fn is_of(&self, host: &str, name: &str) -> bool {
        self.host == host && self.name == name
    }

    fn holds(&self, value: &str) -> bool {
        match self.form {
            Form::Exact => self.value == value,
            // One that no longer compiles holds nothing.
            Form::Pattern => WholeValue::compile(&self.value, Bounds::ENGINE).is_ok_and(|pattern| pattern.holds(value)),
        }
    }

    /// By service, tool and position; the value last, as it is written. Escaped only where it could not be shown as it
    /// is, which pledge refuses at `agents start`.
    #[must_use]
    pub fn words(&self) -> String {
        let how = match self.form {
            Form::Exact => "exactly",
            Form::Pattern => "a pattern, the whole value matches",
        };
        let tool = self.action.replace(' ', "_");
        let line = format!("{}@{} {tool}.{} {how}: {}", self.name, self.host, self.position, self.value);
        if p_ermit::text::check(&line).is_ok() { line } else { crate::outside::text(&line) }
    }
}

/// A narrowing as the person asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// `name@host`; needed where the delegation is for more than one service.
    pub service: Option<String>,
    /// The tool's name: the action's words joined by `_`.
    pub tool: String,
    /// The position's name.
    pub position: String,
    /// Exact value or pattern.
    pub form: Form,
    /// The value or the pattern.
    pub value: String,
}

impl Asked {
    /// Reads `[name@host/]tool.position=value`. Everything after the first `=` is the value.
    #[must_use]
    pub fn parse(text: &str, form: Form) -> Option<Self> {
        let (left, value) = text.split_once('=')?;
        let (service, left) = match left.rsplit_once('/') {
            Some((service, rest)) => (Some(service), rest),
            None => (None, left),
        };
        let (tool, position) = left.split_once('.')?;
        if tool.is_empty() || position.is_empty() || position.contains('.') || service.is_some_and(|s| !s.contains('@'))
        {
            return None;
        }
        Some(Self {
            service: service.map(str::to_owned),
            tool: tool.to_owned(),
            position: position.to_owned(),
            form,
            value: value.to_owned(),
        })
    }
}

/// Why a narrowing that was asked for cannot be granted.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// It names no service where there are several, or one the delegation is not for.
    Service,
    /// No verified entry of the service marks this position of this tool narrowable.
    NotOffered,
    /// The service's entry has not come since pledge started, so what it marks is not known.
    NotCome,
    /// The value holds a character that cannot be shown as it is.
    NotShowable,
    /// The pattern does not compile; why, in the engine's words.
    Pattern(String),
}

/// The narrowings of a delegation for `services`, sorted, each once. `narrowable` is what a service's good entry marks,
/// or why pledge has no signed names for it. `Err`: which of `asked` cannot be granted, and why.
pub(crate) fn resolve(
    asked: &[Asked],
    services: &[DelegatedService],
    narrowable: &dyn Fn(&DelegatedService) -> Result<Narrowable, Unplaced>,
) -> Result<Vec<Narrowing>, (usize, Unfit)> {
    let one = |asked: &Asked| {
        let service = match &asked.service {
            Some(text) => services.iter().find(|s| *text == format!("{}@{}", s.name, s.host)),
            None => services.first().filter(|_| services.len() == 1),
        };
        let service = service.ok_or(Unfit::Service)?;
        // An action's word holds no `_` and no space is part of a tool's name, so this is exact.
        let action = asked.tool.replace('_', " ");
        let all = narrowable(service).map_err(|why| match why {
            Unplaced::NoEntry => Unfit::NotOffered,
            Unplaced::NotCome => Unfit::NotCome,
        })?;
        let marked =
            !asked.tool.contains(' ') && all.get(&action).is_some_and(|names| names.contains_key(&asked.position));
        if !marked {
            return Err(Unfit::NotOffered);
        }
        if p_ermit::text::check(&asked.value).is_err() {
            return Err(Unfit::NotShowable);
        }
        if asked.form == Form::Pattern {
            WholeValue::compile(&asked.value, Bounds::ENGINE).map_err(Unfit::Pattern)?;
        }
        Ok(Narrowing {
            host: service.host.clone(),
            name: service.name.clone(),
            action,
            position: asked.position.clone(),
            form: asked.form,
            value: asked.value.clone(),
        })
    };
    let mut all =
        asked.iter().enumerate().map(|(n, asked)| one(asked).map_err(|why| (n, why))).collect::<Result<Vec<_>, _>>()?;
    all.sort_unstable();
    all.dedup();
    Ok(all)
}

/// Why a call is not within what its delegation narrows: the narrowed name it failed at.
#[derive(Debug)]
pub(crate) enum Outside<'a> {
    /// The service's entry no longer marks the name narrowable.
    Unmarked(&'a Narrowing),
    /// The call has no value at the position, or one that none of the position's values and patterns holds.
    Value(&'a Narrowing),
}

/// Holds a call of `action` with `params` against `narrowings`, those of the call's service, by what that service's
/// entry marks now. A name the entry no longer marks refuses every call of the service, whatever its action: a release
/// that renames an action or a position cannot widen the delegation.
pub(crate) fn check<'a>(
    narrowings: &[&'a Narrowing],
    narrowable: &Narrowable,
    action: &str,
    params: &[String],
) -> Result<(), Outside<'a>> {
    let place = |n: &Narrowing| narrowable.get(&n.action).and_then(|names| names.get(&n.position)).copied();
    if let Some(unmarked) = narrowings.iter().find(|n| place(n).is_none()) {
        return Err(Outside::Unmarked(unmarked));
    }
    let mut positions: BTreeMap<&str, Vec<&'a Narrowing>> = BTreeMap::new();
    for n in narrowings.iter().filter(|n| n.action == action) {
        positions.entry(&n.position).or_default().push(n);
    }
    for of_position in positions.into_values() {
        let value = of_position.first().and_then(|n| place(n)).and_then(|at| params.get(at));
        if !value.is_some_and(|value| of_position.iter().any(|n| n.holds(value))) {
            return Err(Outside::Value(of_position[0]));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrowing_is_read_as_tool_position_and_value_with_the_service_before_it() {
        let asked = Asked::parse("command@city.example/mail_send.to=a=b/c.d", Form::Pattern).expect("read");
        assert_eq!(
            (asked.service.as_deref(), asked.tool.as_str(), asked.position.as_str(), asked.value.as_str()),
            (Some("command@city.example"), "mail_send", "to", "a=b/c.d")
        );
        assert_eq!(Asked::parse("mail_send.to=", Form::Exact).expect("read").service, None);
        // A service spelled as `--service host/name=url` spells it is not one of the site's.
        for text in ["mail_send.to", "mail_send=x", "city.example/command/mail_send.to=x", "a.b.c=x", ".to=x"] {
            assert_eq!(Asked::parse(text, Form::Exact), None, "{text}");
        }
    }
}
