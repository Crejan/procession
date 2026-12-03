//! The MCP layer of `probe serve` is `p_act::service::mcp`'s (JSON-RPC over HTTP, the stream with its head at acceptance and its
//! keep-alive comments, every refusal and its code: the same for every service). What is probe's is here: the wording `initialize` says,
//! and the tool list built from the verb table.

use serde_json::{Value, json};

use crate::table::{self, Availability, Verb};

pub use p_act::service::mcp::{
    BODY_MAX, Collect, HttpRequest, HttpResponse, KEEPALIVE, MESSAGE_MAX, Mcp, PROTOCOL_VERSION, RECORDS_IN_TEXT,
    ResponseWriter, tool_result,
};

/// What `initialize` says in words to an agent.
pub(crate) const INSTRUCTIONS: &str = "Each tool is one action of this host's diagnostics service. A call may need your person's approval and then waits for it until its deadline. \
The first text content of a result is an outcome: declined and refused are decisions, do not repeat the call unchanged; refused with try-later may be asked again later; expired and unavailable mean nothing happened.";

/// One line of text, no control character, the worst-case rating first.
pub(crate) fn description(row: &Verb) -> String {
    let r = row.rating;
    let text = format!(
        "Rated (worst case): exposure {}, damage {}, disruption {}. {}. Your person may be asked; the call waits until its deadline.",
        table::exposure(r.exposure),
        table::damage(r.damage),
        table::disruption(r.disruption),
        row.summary
    );
    // Nothing about text from the host here: the mark is `procession/host_text` in `_meta` (required for every tool),
    // and `pact` words the warning itself, the same for every service.
    debug_assert!(text.len() <= DESCRIPTION_MAX && !text.contains('\n'));
    text
}

/// A description is one line of at most this many characters, the service's alone.
pub const DESCRIPTION_MAX: usize = 600;

fn schema(row: &Verb) -> Value {
    let max_items = if row.args.takes_any() { 64 } else { 0 };
    let pattern = format!("^(?:{})$", crate::rules::argument_pattern());
    json!({
        "type": "object",
        "properties": {
            "params": {"type": "array", "maxItems": max_items, "items": {"type": "string", "maxLength": 512, "pattern": pattern}},
            "claim": {"type": "string", "maxLength": 200},
        },
        "required": ["params"],
        "additionalProperties": false,
    })
}

/// The tool list, from the verb table: a tool for every row that is ready.
#[must_use]
pub fn tools() -> Vec<Value> {
    table::verbs()
        .filter(|row| matches!(row.availability, Availability::Ready(_)))
        .map(|row| {
            let r = row.rating;
            json!({
                "name": format!("{}_{}", row.noun, row.verb),
                "title": row.label(),
                "description": description(row),
                "inputSchema": schema(row),
                "annotations": {"readOnlyHint": r.damage == p_act::rating::Damage::None, "destructiveHint": r.damage == p_act::rating::Damage::Lasting, "openWorldHint": false},
                "_meta": {"procession/host_text": row.host_text, "procession/rating": {"exposure": table::exposure(r.exposure), "damage": table::damage(r.damage), "disruption": table::disruption(r.disruption)}},
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_list_is_what_the_catalogue_of_the_actions_lists() {
        use p_act::service::Actions as _;
        struct NoRun;
        impl crate::runner::Runner for NoRun {
            fn run(
                &self,
                _: crate::table::Within,
                _: &str,
                _: i64,
                _: &str,
                _: &[String],
            ) -> Result<crate::runner::RunOutput, crate::runner::RunError> {
                Err(crate::runner::RunError::NotStarted("a test of the listing runs nothing".into()))
            }
        }
        let actions = crate::service::ProbeActions::new(Box::new(NoRun));
        assert_eq!(tools(), actions.listing(), "one source: the table's rows, listed by p_act");
        assert!(actions.check_catalogue().is_ok());
    }

    #[test]
    fn every_ready_row_has_one_tool_with_a_unique_short_name() {
        let tools = tools();
        let ready = table::verbs().filter(|row| matches!(row.availability, Availability::Ready(_))).count();
        assert_eq!(tools.len(), ready);
        let mut names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), ready);
        assert!(names.iter().all(|n| n.len() <= 64 && !n.contains(' ')));
        assert!(
            !names.iter().any(|n| n == "rt_jitter" || n == "run_command"),
            "unavailable and service-only rows are not offered"
        );
    }

    #[test]
    fn a_description_is_one_printable_line_of_at_most_600_characters_with_the_rating_first() {
        for row in table::verbs().filter(|row| matches!(row.availability, Availability::Ready(_))) {
            let text = description(row);
            assert!(text.starts_with("Rated (worst case): exposure "), "{text}");
            assert!(text.len() <= 600 && !text.chars().any(char::is_control), "{text}");
        }
    }

    #[test]
    fn a_verb_without_arguments_offers_none() {
        let kit = tools().into_iter().find(|t| t["name"] == "sys_kit").unwrap();
        assert_eq!(kit["inputSchema"]["properties"]["params"]["maxItems"], 0);
        assert_eq!(kit["inputSchema"]["additionalProperties"], false);
    }

    #[test]
    fn every_tool_has_the_host_text_mark_in_its_meta_and_a_description_of_one_line_that_is_the_services_alone() {
        for tool in tools() {
            let description = tool["description"].as_str().unwrap();
            assert!(tool["_meta"]["procession/host_text"].is_boolean(), "required for every tool: {}", tool["name"]);
            assert!(description.len() <= DESCRIPTION_MAX && !description.contains('\n'), "{}", tool["name"]);
            // The warning about text from the host is `pact`'s, in its own words; none of ours is in a description.
            assert!(!description.to_lowercase().contains("host"), "{description}");
            assert!(tool["inputSchema"]["properties"].get("wait_seconds").is_none(), "wait_seconds is not ours");
        }
        let names: Vec<_> = tools()
            .iter()
            .filter(|t| t["_meta"]["procession/host_text"] == true)
            .map(|t| t["name"].to_string())
            .collect();
        assert!(
            names.iter().any(|n| n.contains("sys_kit")) && names.iter().any(|n| n.contains("rt_procs")),
            "{names:?}"
        );
    }
}
