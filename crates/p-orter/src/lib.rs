//! `porter`: the general command service of the approval system. It offers compiled **catalogues** of commands to
//! agents: each command has a pattern per parameter, a rating, an argument vector, a parser of its output and an
//! account it runs as. `porter serve` runs under an account of its own and reaches a catalogue's account only through
//! one sudo rule to `porter run <catalogue> <verb>` ([`runner`]). Everything about a call (the request, the broker, the
//! approval, the used identifiers, MCP over HTTPS) is `p_act::service`'s. The first catalogue is the city mail
//! ([`mail`]).

pub mod commands;
pub mod exec;
pub mod mail;
pub mod runner;
pub mod service;
pub mod settings;

use p_act::pattern::{Bounds, WholeValue};
use p_act::rating::Rating;
use p_act::service::ToolSpec;

/// The service's name in a call, the principal `porter@<host>` and the MCP server name.
pub const SERVICE_NAME: &str = "porter";

/// A catalogue: a module of this crate, switched on per host by the settings. A new command is a change of the crate.
///
/// An action is `<catalogue> <words>`; the runner's verb is the words joined by `-`.
pub trait Catalogue: Send + Sync {
    /// The first word of its actions, and its name in the settings and in the sudo rule.
    fn name(&self) -> &'static str;

    /// Its tools, each with a pattern for each position.
    fn tools(&self) -> Vec<ToolSpec>;

    /// The account its commands run as.
    fn account(&self) -> &str;

    /// How a call rates; `None` for an action it does not have.
    fn rate(&self, action: &str, params: &[String]) -> Option<Rating>;

    /// Runs `verb` with parameters that have passed [`accepted`]. Called in the runner, under [`Catalogue::account`].
    fn run(&self, verb: &str, params: &[String]) -> runner::Ran;
}

/// The action of `catalogue` whose runner verb is `verb`.
#[must_use]
pub fn action(catalogue: &str, verb: &str) -> String {
    format!("{catalogue} {}", verb.replace('-', " "))
}

/// The runner verb of an action of `catalogue`.
#[must_use]
pub fn verb(catalogue: &str, action: &str) -> Option<String> {
    action.strip_prefix(catalogue)?.strip_prefix(' ').map(|words| words.replace(' ', "-"))
}

/// Whether the number of `params` and the length of each are the tool's. **What the core does not check** (a listing's
/// counts and lengths are description there).
#[must_use]
pub fn sized(tool: &ToolSpec, params: &[String]) -> bool {
    (tool.min_params..=tool.max_params).contains(&params.len())
        && params.iter().zip(&tool.positions).all(|(param, position)| param.len() <= position.max_len)
}

/// [`sized`], and each parameter held whole by its position's pattern, and shown whole by the rule for strings: the
/// runner's own check. It does not rely on the service that called it: whoever holds the service's account can call the
/// runner with any words.
#[must_use]
pub fn accepted(tool: &ToolSpec, params: &[String]) -> bool {
    sized(tool, params)
        && params.iter().map(String::len).sum::<usize>() <= p_act::limits::MAX_CALL_BYTES
        && params.iter().zip(&tool.positions).all(|(param, position)| {
            p_ermit::text::check(param).is_ok()
                && position.pattern.as_deref().is_some_and(|pattern| {
                    WholeValue::compile(pattern, Bounds::ENGINE).is_ok_and(|whole| whole.holds(param))
                })
        })
}
