//! `describe` (SPEC 7.2): what an adapter offers, read and checked.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::choices::is_pointer;
use crate::{Call, ChoiceSource, EventName, SCHEMA_VERSION, Schema, SchemaError, Wrong};

// ASSUMED (SPEC 7 names no limit): bounds of what a description may hold.
const MAX_ENTRIES: usize = 64;
const MAX_NAME_CHARS: usize = 64;
const MAX_TITLE_CHARS: usize = 100;
const MAX_CONFIRM_CHARS: usize = 500;

/// The type of a status field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    /// Text.
    Text,
    /// `true` or `false`.
    Bool,
    /// A number.
    Number,
    /// RFC 3339.
    Timestamp,
    /// An `http(s)` URL.
    Url,
    /// One of the field's `values`.
    Enum,
}

/// A field of the status panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusField {
    /// The key in a status answer.
    pub name: String,
    /// Shown text.
    pub title: String,
    /// Its type.
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// The values of an `enum`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

/// Who may run an action. The core checks it before it calls; administrators of the resource may run every action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Requires {
    /// Holder of a reservation of the resource.
    Holder,
    /// Holder, or a person a reservation is shared with.
    HolderOrSharee,
    /// Whoever may reserve the resource.
    ReserveGroup,
    /// Administrators.
    Admin,
}

/// What an action's `result` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResultKind {
    /// Nothing.
    None,
    /// Text.
    Text,
    /// An `http(s)` URL.
    Url,
    /// An `http(s)` URL that is a bearer secret: to the caller only, never stored, logged, in an event or over MCP.
    SecretUrl,
}

/// The rating of an action for the approval system (`doc/approvals.md`, R4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rating {
    /// `open`, `internal` or `secret`.
    pub exposure: String,
    /// `none`, `recoverable` or `lasting`.
    pub damage: String,
    /// `none`, `brief` or `outage`.
    pub disruption: String,
}

/// An action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// Its name: lower-case words `[a-z][a-z0-9-]*` separated by single spaces.
    pub name: String,
    /// The button's text.
    pub title: String,
    /// Who may run it.
    pub requires: Requires,
    /// A JSON Schema for the parameters, which are an object.
    pub params: Value,
    /// What it answers.
    pub result: ResultKind,
    /// For MCP.
    pub rating: Rating,
    /// Asked before it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// The parameters in the order a flat list of strings carries them; without it the action is not offered over MCP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params_order: Option<Vec<String>>,
    /// For a parameter of type `string`, the sources of its choices: their values are the only ones it may take
    /// ([`Action::resolve_choices`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Vec<ChoiceSource>>,
}

/// An adapter's description.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Describe {
    /// [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// The capability's name: the name the configuration binds the command to.
    pub capability: String,
    /// A JSON Schema for the capability's settings on a resource.
    pub settings: Value,
    /// The fields of the status panel.
    #[serde(default)]
    pub status: Vec<StatusField>,
    /// The actions.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// The events the adapter wants.
    #[serde(default)]
    pub events: Vec<EventName>,
}

/// The compiled schemas of a checked description.
#[derive(Debug, Clone)]
pub struct Schemas {
    settings: Schema,
    params: BTreeMap<String, Schema>,
}

fn text(s: &str, member: String, max: usize) -> Result<(), Wrong> {
    if s.is_empty() || s.chars().count() > max {
        return Err(Wrong::new(member, "is empty or too long"));
    }
    p_ermit::text::check(s).map_err(|_| Wrong::new(member, "breaks the text rule"))
}

fn word(w: &str) -> bool {
    w.starts_with(|c: char| c.is_ascii_lowercase())
        && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn action_name(s: &str) -> bool {
    s.len() <= MAX_NAME_CHARS && s.split(' ').all(word)
}

fn field_name(s: &str) -> bool {
    s.len() <= MAX_NAME_CHARS
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl Describe {
    /// Check every member and compile every schema.
    ///
    /// # Errors
    /// The first wrong member.
    pub fn compile(&self) -> Result<Schemas, Wrong> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(Wrong::new("schema_version", "is not 1"));
        }
        if self.status.len() > MAX_ENTRIES || self.actions.len() > MAX_ENTRIES {
            return Err(Wrong::new("describe", "has too many fields or actions"));
        }
        let broken = |member: String| move |_: SchemaError| Wrong::new(member, "is not a usable JSON Schema");
        let settings = Schema::compile(&self.settings).map_err(broken("settings".to_owned()))?;
        let mut seen = BTreeSet::new();
        for (i, f) in self.status.iter().enumerate() {
            if !field_name(&f.name) || !seen.insert(f.name.as_str()) {
                return Err(Wrong::new(format!("status[{i}].name"), "is not a name, or is there twice"));
            }
            text(&f.title, format!("status[{i}].title"), MAX_TITLE_CHARS)?;
            if (f.kind == FieldType::Enum) == f.values.is_empty() || f.values.len() > MAX_ENTRIES {
                return Err(Wrong::new(format!("status[{i}].values"), "belongs to an enum, and an enum has some"));
            }
            for v in &f.values {
                text(v, format!("status[{i}].values"), MAX_TITLE_CHARS)?;
            }
        }
        let mut params = BTreeMap::new();
        for (i, a) in self.actions.iter().enumerate() {
            if !action_name(&a.name) || params.contains_key(&a.name) {
                return Err(Wrong::new(format!("actions[{i}].name"), "is not action words, or is there twice"));
            }
            text(&a.title, format!("actions[{i}].title"), MAX_TITLE_CHARS)?;
            if let Some(c) = &a.confirm {
                text(c, format!("actions[{i}].confirm"), MAX_CONFIRM_CHARS)?;
            }
            let r = &a.rating;
            if !["open", "internal", "secret"].contains(&r.exposure.as_str())
                || !["none", "recoverable", "lasting"].contains(&r.damage.as_str())
                || !["none", "brief", "outage"].contains(&r.disruption.as_str())
            {
                return Err(Wrong::new(format!("actions[{i}].rating"), "has a value that is not on its scale"));
            }
            if let Some(order) = &a.params_order {
                let distinct: BTreeSet<&str> = order.iter().map(String::as_str).collect();
                if order.len() > MAX_ENTRIES || distinct.len() != order.len() {
                    return Err(Wrong::new(format!("actions[{i}].params_order"), "is too long or names one twice"));
                }
                for n in order {
                    text(n, format!("actions[{i}].params_order"), MAX_NAME_CHARS)?;
                }
            }
            // The names and titles of a parameter schema reach a page: the whole schema keeps the text rule.
            if !crate::reply::keeps_the_rule(&a.params) {
                return Err(Wrong::new(format!("actions[{i}].params"), "breaks the text rule"));
            }
            let schema = Schema::compile(&a.params).map_err(broken(format!("actions[{i}].params")))?;
            check_sources(a, i)?;
            params.insert(a.name.clone(), schema);
        }
        Ok(Schemas { settings, params })
    }

    /// The action of that name.
    #[must_use]
    pub fn action(&self, name: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.name == name)
    }

    /// An adapter's second check of the parameters of an `act`: against the action's schema, with the validator the
    /// core used, and against its choices, with the resolver the core used.
    ///
    /// # Errors
    /// Not an `act`, no such action, a schema that cannot be used, or parameters that do not fit or are no choice.
    pub fn check_params(&self, call: &Call) -> Result<(), Wrong> {
        let Call::Act { resource, reservations, action, params, caller, .. } = call else {
            return Err(Wrong::new("call", "is no act"));
        };
        let a = self.action(action).ok_or(Wrong::new("action", "is none of the description"))?;
        let schema = Schema::compile(&a.params).map_err(|_| Wrong::new("params", "schema is not usable"))?;
        check_object(&schema, params)?;
        a.check_choices(resource, reservations, &caller.login, params)
    }
}

/// The `choices` of the action `a`, the `i`th: each names a property of type `string`, and each pointer is one.
fn check_sources(a: &Action, i: usize) -> Result<(), Wrong> {
    let wrong = |why| Err(Wrong::new(format!("actions[{i}].choices"), why));
    for (name, sources) in &a.choices {
        let kind = a.params.get("properties").and_then(|p| p.get(name)).and_then(|p| p.get("type"));
        if kind.and_then(Value::as_str) != Some("string") {
            return wrong("names a parameter that is not a property of type string");
        }
        if sources.len() > MAX_ENTRIES {
            return wrong("has too many sources");
        }
        for s in sources {
            if let ChoiceSource::Settings { pointer } = s
                && (!is_pointer(pointer) || p_ermit::text::check(pointer).is_err())
            {
                return wrong("has a pointer that is not a JSON pointer, or breaks the text rule");
            }
        }
    }
    Ok(())
}

fn check_object(schema: &Schema, params: &Value) -> Result<(), Wrong> {
    if !params.is_object() {
        return Err(Wrong::new("params", "are not an object"));
    }
    schema.check(params).map_err(|e| Wrong::new(format!("params{} ({})", e.at, e.keyword), "does not fit the schema"))
}

impl Schemas {
    /// Whether a resource's settings of this capability fit.
    ///
    /// # Errors
    /// The first thing that does not.
    pub fn check_settings(&self, settings: &Value) -> Result<(), SchemaError> {
        self.settings.check(settings)
    }

    /// Whether the parameters of a call of `action` are an object that fits its schema.
    ///
    /// # Errors
    /// No such action, or they do not.
    pub fn check_params(&self, action: &str, params: &Value) -> Result<(), Wrong> {
        let schema = self.params.get(action).ok_or(Wrong::new("action", "is none of the description"))?;
        check_object(schema, params)
    }
}

/// An adapter's answer to `describe` for the capability `capability`: strict JSON (no repeated key, no unknown member),
/// checked and compiled.
///
/// # Errors
/// What is wrong with it.
pub fn read_describe(stdout: &[u8], capability: &str) -> Result<(Describe, Schemas), Wrong> {
    let d: Describe = p_ermit::json::from_slice(stdout)
        .map_err(|e| Wrong::new(e.to_string(), "the description is not the JSON expected"))?;
    if d.capability != capability {
        return Err(Wrong::new("capability", "is not the name the configuration binds this command to"));
    }
    let schemas = d.compile()?;
    Ok((d, schemas))
}
