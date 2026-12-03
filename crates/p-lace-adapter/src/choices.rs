//! The choices of an action's parameters (SPEC 7.2): values the register gives per resource and caller. This is the one
//! resolver: the core fills its forms and checks a call with it, and an adapter's second check runs it again.

use std::collections::{BTreeMap, BTreeSet};

use p_ermit::text;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Action, Reservation, Resource, Wrong};

/// Where choices of a parameter come from. The list is closed.
// `Holder {}` and `Caller {}` and not unit variants: serde refuses an unknown member only beside fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "lowercase", deny_unknown_fields)]
pub enum ChoiceSource {
    /// The array of strings at a JSON pointer in the resource's settings of the capability; nothing where it is absent
    /// or not an array of strings.
    Settings {
        /// The JSON pointer.
        pointer: String,
    },
    /// The login of the holder of the reservation the action concerns ([`concerned`]); nothing where there is none.
    Holder {},
    /// The caller's login.
    Caller {},
}

/// The reservation an action concerns, `open` being the resource's open ones: the caller's own; else the one shared with
/// the caller, if it is one; else the resource's one reservation. The accounts of `reservation_logins` go to it too.
#[must_use]
pub fn concerned<'a>(open: &'a [Reservation], caller: &str) -> Option<&'a Reservation> {
    let only = |mut found: Vec<&'a Reservation>| if found.len() == 1 { found.pop() } else { None };
    open.iter()
        .find(|r| r.holder == caller)
        .or_else(|| only(open.iter().filter(|r| r.shared_with.iter().any(|s| s.login == caller)).collect()))
        .or_else(|| only(open.iter().collect()))
}

/// Whether `p` is a JSON pointer (RFC 6901).
pub(crate) fn is_pointer(p: &str) -> bool {
    (p.is_empty() || p.starts_with('/')) && p.split('~').skip(1).all(|after| after.starts_with(['0', '1']))
}

impl ChoiceSource {
    fn values<'a>(&self, resource: &'a Resource, open: &'a [Reservation], caller: &'a str) -> Vec<&'a str> {
        match self {
            ChoiceSource::Settings { pointer } => resource
                .settings
                .pointer(pointer)
                .and_then(Value::as_array)
                .and_then(|a| a.iter().map(Value::as_str).collect())
                .unwrap_or_default(),
            ChoiceSource::Holder {} => concerned(open, caller).map(|r| r.holder.as_str()).into_iter().collect(),
            ChoiceSource::Caller {} => vec![caller],
        }
    }
}

impl Action {
    /// For every parameter that names sources: the only values it may take on `resource` (with the capability's
    /// settings) for `caller`, `open` being the open reservations; in the order of the sources, none twice. An empty
    /// list: the parameter cannot be given.
    #[must_use]
    pub fn resolve_choices(
        &self,
        resource: &Resource,
        open: &[Reservation],
        caller: &str,
    ) -> BTreeMap<String, Vec<String>> {
        self.choices
            .iter()
            .map(|(name, sources)| {
                let mut seen = BTreeSet::new();
                let values = sources
                    .iter()
                    .flat_map(|s| s.values(resource, open, caller))
                    .filter(|v| seen.insert(*v))
                    .map(str::to_owned)
                    .collect();
                (name.clone(), values)
            })
            .collect()
    }

    /// Whether every parameter of `params` that names sources has one of its choices. The schema is checked apart.
    ///
    /// # Errors
    /// The first parameter whose value is none of them.
    pub fn check_choices(
        &self,
        resource: &Resource,
        open: &[Reservation],
        caller: &str,
        params: &Value,
    ) -> Result<(), Wrong> {
        for (name, values) in self.resolve_choices(resource, open, caller) {
            if let Some(given) = params.get(&name)
                && !given.as_str().is_some_and(|g| values.iter().any(|v| v == g))
            {
                let name = text::escape_clipped(&name, 120).text;
                return Err(Wrong::new(
                    format!("params/{name} (choices)"),
                    "is none of the choices the register gives",
                ));
            }
        }
        Ok(())
    }
}
