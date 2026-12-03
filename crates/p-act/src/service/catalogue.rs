//! What a service offers, as data: one [`ToolSpec`] for each action it has, and **nothing else says what its tools are**.
//! `Actions::catalogue` is the only source; what the core needs to know of an action (does it take parameters, can its
//! output carry text that is not the service's) and the `tools/list` the model's signer reads (`pact`) are both derived
//! from it, so they cannot disagree. A tool listing that `pact` would drop is refused here, when the catalogue is checked,
//! not by the agent's side later.
//!
//! The listing is exactly what `pact::catalogue` reads: a name (the action's words joined by `_`), a one-line description of
//! at most 600 characters that is the service's alone (the rating first, by the service's choice), a schema with only
//! `params` and `claim` (`wait_seconds` is `pact`'s), and `_meta` with the required boolean `procession/host_text` (and the
//! exact rating, for clients). `pact` adds its own sentence to the description of a tool marked `host_text`; a description
//! must not hold it. A tool may describe its parameters by position ([`ToolSpec::positions`]): `prefixItems` with a `title`,
//! a `maxLength` and a `pattern` for each place; a tool that does not has the listing it always had.
//!
//! **A pattern is a check of the core** ([`crate::pattern`]): before any rule of the service's own sees a call, each
//! parameter must be matched as a whole by the pattern of its position, or by the tool's pattern for all parameters. The
//! lengths and counts of a listing stay description. What a model's client is told of a pattern is description too.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use crate::Narrowable;
use crate::limits::{MAX_CLAIM_CHARS, MAX_PARAM_BYTES, MAX_PARAMS};
use crate::pattern::{Bounds, WholeValue};
use crate::rating::{Damage, Rating};

/// The longest a tool's description is, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 600;
/// The longest a tool's title is, in characters.
pub const MAX_TITLE_CHARS: usize = 100;
/// The longest a pattern in a listing is, in characters (`pact` drops a tool with a longer one).
pub const MAX_PATTERN_CHARS: usize = 512;
/// The longest a catalogue's pattern is as written, in characters, a position's or the one for all parameters: its
/// listing form ([`anchored`]) adds six.
pub const MAX_CATALOGUE_PATTERN_CHARS: usize = MAX_PATTERN_CHARS - 6;

/// One position of a tool's parameters: what the listing says of the parameter at this place in the list, and the pattern
/// the core holds it to. `pact` shows it to a model's client as `prefixItems` (the name as the entry's `title`); the call
/// stays a list of strings and the dialog shows the strings.
///
/// **The pattern is a check**: the core refuses a call whose parameter at this place it does not match as a whole, before
/// `Actions::arguments_ok` and `Actions::rate`. A service that takes an empty string for "not given" needs a pattern that
/// matches it. **The length, and a tool's `min_params`, are description and not a check that anyone may rely on**:
/// neither `pact` nor a client is trusted to apply them, nor does the core; they are `Actions::arguments_ok`'s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamSpec {
    /// What the model calls this parameter: `[a-z][a-z0-9_]{0,31}`, and no two positions of a tool the same.
    pub name: String,
    /// How long it is at most, in bytes (1 to [`MAX_PARAM_BYTES`]).
    pub max_len: usize,
    /// What the whole parameter matches, in the `regex` crate's syntax; printable ASCII, at most
    /// [`MAX_CATALOGUE_PATTERN_CHARS`] characters. The model's client is told it anchored, as `^(?:<pattern>)$`.
    pub pattern: Option<String>,
    /// Whether a delegation may narrow this position: the service's entry in the broker's list then names it with its
    /// place ([`narrowable`]). The core narrows nothing.
    pub narrowable: bool,
}

pub use crate::text::{MAX_POSITION_NAME_CHARS, MAX_TOOL_NAME_CHARS, is_position_name};

/// What a catalogue's pattern must be: printable ASCII of at most `max` characters that compiles within the engine's
/// standard limits.
fn check_pattern(pattern: &str, max: usize) -> Result<(), String> {
    if pattern.chars().count() > max || !pattern.bytes().all(|b| (b' '..0x7f).contains(&b)) {
        return Err(format!("is not printable ASCII of at most {max} characters"));
    }
    WholeValue::compile(pattern, Bounds::ENGINE).map(drop).map_err(|why| format!("is refused by the engine: {why}"))
}

/// A position's pattern as the listing says it: a JSON Schema `pattern` matches a part of a string unless it is anchored.
fn anchored(pattern: &str) -> String {
    format!("^(?:{pattern})$")
}

/// The catalogue's patterns, compiled once each: a call is held to them before it has a slot, for a caller nobody has
/// verified.
#[derive(Debug, Default)]
pub(super) struct Patterns(Mutex<HashMap<String, Arc<WholeValue>>>);

impl Patterns {
    /// Whether every parameter of `params` is matched as a whole by its pattern of `tool`, if it has one.
    ///
    /// # Errors
    /// A pattern of the tool does not compile (a catalogue that was never checked).
    pub(super) fn hold(&self, tool: &ToolSpec, params: &[String]) -> Result<bool, String> {
        for (index, param) in params.iter().enumerate() {
            let Some(pattern) = tool.pattern_at(index) else { continue };
            if !self.compiled(pattern)?.holds(param) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn compiled(&self, pattern: &str) -> Result<Arc<WholeValue>, String> {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(whole) = known.get(pattern) {
            return Ok(Arc::clone(whole));
        }
        let whole = Arc::new(WholeValue::compile(pattern, Bounds::ENGINE)?);
        known.insert(pattern.to_owned(), Arc::clone(&whole));
        Ok(whole)
    }
}

/// One action of a service, and what an agent and a person are told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// The action as a call names it: lower-case words separated by single spaces (`rt procs`).
    pub action: String,
    /// The title shown to a person (usually the action).
    pub title: String,
    /// One line, at most [`MAX_DESCRIPTION_CHARS`] characters, with no control or bidirectional character and **not**
    /// `pact`'s sentence about host text. The service's own words.
    pub description: String,
    /// The worst case this action can rate (the rating of a call is `Actions::rate`'s, never above it).
    pub rating: Rating,
    /// Whether the output can carry text that is not the service's (what runs on the host chose it, or a file that is
    /// read). Signed in the request, and shown to the model as `pact`'s sentence.
    pub host_text: bool,
    /// How many parameters at most: 0 for an action that takes none (at most [`MAX_PARAMS`]).
    pub max_params: usize,
    /// How long a parameter is at most, in bytes (at most [`MAX_PARAM_BYTES`]).
    pub param_max_len: usize,
    /// What every parameter matches as a whole, in the `regex` crate's syntax; printable ASCII, at most
    /// [`MAX_CATALOGUE_PATTERN_CHARS`] characters. A check of the core, like [`ParamSpec::pattern`], and listed
    /// anchored like it.
    pub param_pattern: Option<String>,
    /// The parameters described by position, for the model: empty for a tool that does not (the listing is then exactly what
    /// it was before positions existed). With positions, `max_params` is their number, `param_pattern` is `None` (each
    /// position has its own), `param_max_len` is not used, and the listing says `prefixItems` and `items: false`.
    /// Of a position only the pattern is a check: see [`ParamSpec`]. A parameter that is optional **in the middle** is the
    /// service's own convention (an empty string), not the schema's.
    pub positions: Vec<ParamSpec>,
    /// With positions: how many leading positions a call must give (`minItems`); the rest are optional and trailing. At most
    /// `positions.len()`; 0 for a tool without positions. Too few is the service's to refuse (`arguments_ok`).
    pub min_params: usize,
}

impl ToolSpec {
    /// The name a model uses: the action's words joined by `_`.
    #[must_use]
    pub fn tool_name(&self) -> String {
        self.action.replace(' ', "_")
    }

    /// Whether the action takes any parameter at all.
    #[must_use]
    pub fn takes_params(&self) -> bool {
        self.max_params > 0
    }

    /// Why this is not a tool `pact` would offer, in words; `Ok` if it is. The same rules `pact` applies to a listing
    /// (`pact::catalogue`), so a service finds out at its start and not from an agent's log.
    ///
    /// # Errors
    /// The first rule it breaks.
    pub fn check(&self) -> Result<(), String> {
        let tool = self.tool_name();
        let what = |why: &str| format!("the tool `{}`: {why}", crate::error::shown(&self.action, 64));
        if !crate::text::is_action(&self.action) || self.action.is_empty() {
            return Err(what("the action is not lower-case words separated by single spaces"));
        }
        if tool.chars().count() > MAX_TOOL_NAME_CHARS {
            return Err(what("the name is longer than 64 characters"));
        }
        one_line("description", &self.description, MAX_DESCRIPTION_CHARS).map_err(|why| what(&why))?;
        one_line("title", &self.title, MAX_TITLE_CHARS).map_err(|why| what(&why))?;
        if self.max_params > MAX_PARAMS {
            return Err(what("more parameters than a call may have"));
        }
        if self.param_max_len == 0 || self.param_max_len > MAX_PARAM_BYTES {
            return Err(what("the parameter length is not between 1 and 512 bytes"));
        }
        if let Some(pattern) = &self.param_pattern {
            check_pattern(pattern, MAX_CATALOGUE_PATTERN_CHARS).map_err(|why| what(&format!("the pattern {why}")))?;
        }
        self.check_positions().map_err(|why| what(&why))
    }

    fn check_positions(&self) -> Result<(), String> {
        if self.positions.is_empty() {
            return if self.min_params == 0 { Ok(()) } else { Err("min_params without positions".into()) };
        }
        if self.param_pattern.is_some() {
            return Err("positions and a pattern for all parameters are one or the other".into());
        }
        if self.max_params != self.positions.len() {
            return Err("max_params is not the number of positions".into());
        }
        if self.min_params > self.positions.len() {
            return Err("min_params is above the number of positions".into());
        }
        for (i, position) in self.positions.iter().enumerate() {
            if !is_position_name(&position.name) {
                return Err(format!("position {i} has a name that is not [a-z][a-z0-9_]{{0,31}}"));
            }
            if self.positions[..i].iter().any(|earlier| earlier.name == position.name) {
                return Err(format!("the position name `{}` is used twice", position.name));
            }
            if position.max_len == 0 || position.max_len > MAX_PARAM_BYTES {
                return Err(format!("position {i} has a length that is not between 1 and 512 bytes"));
            }
            if let Some(pattern) = &position.pattern {
                check_pattern(pattern, MAX_CATALOGUE_PATTERN_CHARS)
                    .map_err(|why| format!("the pattern of position {i} {why}"))?;
            }
        }
        Ok(())
    }

    /// The pattern the parameter at `index` is held to: its position's, or the one for all parameters. A parameter past
    /// the positions has none (their number is `arguments_ok`'s).
    fn pattern_at(&self, index: usize) -> Option<&str> {
        if self.positions.is_empty() {
            self.param_pattern.as_deref()
        } else {
            self.positions.get(index)?.pattern.as_deref()
        }
    }

    /// This tool as an entry of `tools/list` (what `pact` reads; the member order is the writer's to choose).
    #[must_use]
    pub fn listing_entry(&self) -> Value {
        let [exposure, damage, disruption] = crate::request::rating_words(self.rating);
        let params = if self.positions.is_empty() {
            let mut items = json!({"type": "string", "maxLength": self.param_max_len});
            if let Some(pattern) = &self.param_pattern {
                items["pattern"] = json!(anchored(pattern));
            }
            json!({"type": "array", "maxItems": self.max_params, "items": items})
        } else {
            let positions: Vec<Value> = self
                .positions
                .iter()
                .map(|p| {
                    let mut entry = json!({"type": "string", "title": p.name, "maxLength": p.max_len});
                    if let Some(pattern) = &p.pattern {
                        entry["pattern"] = json!(anchored(pattern));
                    }
                    entry
                })
                .collect();
            json!({
                "type": "array",
                "prefixItems": positions,
                "items": false,
                "minItems": self.min_params,
                "maxItems": self.positions.len(),
            })
        };
        json!({
            "name": self.tool_name(),
            "title": self.title,
            "description": self.description,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "params": params,
                    "claim": {"type": "string", "maxLength": MAX_CLAIM_CHARS},
                },
                "required": ["params"],
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": self.rating.damage == Damage::None,
                "destructiveHint": self.rating.damage == Damage::Lasting,
                "openWorldHint": false,
            },
            "_meta": {
                "procession/host_text": self.host_text,
                "procession/rating": {"exposure": exposure, "damage": damage, "disruption": disruption},
            },
        })
    }
}

fn one_line(what: &str, text: &str, max: usize) -> Result<(), String> {
    if text.chars().count() > max {
        return Err(format!("the {what} is longer than {max} characters"));
    }
    if crate::text::check(what, text).is_err() {
        return Err(format!("the {what} has a control or bidirectional character"));
    }
    Ok(())
}

/// Every tool passes [`ToolSpec::check`] and no two have one action or one tool name.
///
/// # Errors
/// The first problem.
pub fn check_catalogue(tools: &[ToolSpec]) -> Result<(), String> {
    for (i, tool) in tools.iter().enumerate() {
        tool.check()?;
        if tools[..i].iter().any(|earlier| earlier.action == tool.action) {
            return Err(format!("the action `{}` is offered twice", crate::error::shown(&tool.action, 64)));
        }
        // The name the model uses is the action's words joined by `_` and nothing else (a `-` stays), so two actions could
        // in principle share one: `pact` drops a name that is not unique, with all of its holders.
        if tools[..i].iter().any(|earlier| earlier.tool_name() == tool.tool_name()) {
            return Err(format!("the tool name `{}` is offered twice", crate::error::shown(&tool.tool_name(), 64)));
        }
    }
    Ok(())
}

/// The member `narrowable` of the service's entry for `tools`: empty if no position of any tool is narrowable. `tools`
/// has passed [`check_catalogue`].
#[must_use]
pub fn narrowable(tools: &[ToolSpec]) -> Narrowable {
    let places = |tool: &ToolSpec| {
        let positions = tool.positions.iter().enumerate().filter(|(_, p)| p.narrowable);
        positions.map(|(place, p)| (p.name.clone(), place)).collect::<BTreeMap<_, _>>()
    };
    tools.iter().map(|tool| (tool.action.clone(), places(tool))).filter(|(_, places)| !places.is_empty()).collect()
}

/// The `tools` of a `tools/list` result for `tools`.
#[must_use]
pub fn listing(tools: &[ToolSpec]) -> Vec<Value> {
    tools.iter().map(ToolSpec::listing_entry).collect()
}
