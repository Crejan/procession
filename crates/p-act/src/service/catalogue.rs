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
//! must not hold it.

use serde_json::{Value, json};

use crate::limits::{MAX_CLAIM_CHARS, MAX_PARAM_BYTES, MAX_PARAMS};
use crate::rating::{Damage, Rating};

/// The longest a tool's description is, in characters (`agent-to-service.md`, section 5).
pub const MAX_DESCRIPTION_CHARS: usize = 600;
/// The longest a tool's title is, in characters.
pub const MAX_TITLE_CHARS: usize = 100;
/// The longest a tool's name is, in characters (what a model's client takes).
pub const MAX_TOOL_NAME_CHARS: usize = 64;
/// The longest a pattern for the parameters is, in characters.
pub const MAX_PATTERN_CHARS: usize = 512;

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
    /// A pattern every parameter matches, as data for the model's client; printable ASCII, at most
    /// [`MAX_PATTERN_CHARS`] characters. The service enforces it itself (`Actions::arguments_ok`).
    pub param_pattern: Option<String>,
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
        if let Some(pattern) = &self.param_pattern
            && (pattern.chars().count() > MAX_PATTERN_CHARS || !pattern.bytes().all(|b| (b' '..0x7f).contains(&b)))
        {
            return Err(what("the pattern is not printable ASCII of at most 512 characters"));
        }
        Ok(())
    }

    /// This tool as an entry of `tools/list` (what `pact` reads; the member order is the writer's to choose).
    #[must_use]
    pub fn listing_entry(&self) -> Value {
        let [exposure, damage, disruption] = crate::request::rating_words(self.rating);
        let mut items = json!({"type": "string", "maxLength": self.param_max_len});
        if let Some(pattern) = &self.param_pattern {
            items["pattern"] = json!(pattern);
        }
        json!({
            "name": self.tool_name(),
            "title": self.title,
            "description": self.description,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "params": {"type": "array", "maxItems": self.max_params, "items": items},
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

/// The `tools` of a `tools/list` result for `tools`.
#[must_use]
pub fn listing(tools: &[ToolSpec]) -> Vec<Value> {
    tools.iter().map(ToolSpec::listing_entry).collect()
}
