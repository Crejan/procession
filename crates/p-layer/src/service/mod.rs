//! `player service`: the service `player` of the approval system, beside the root daemon under an account of its own.
//! Everything about a call (reading it, the request, the broker, the approval and the clearance, the used identifiers, the
//! record, MCP over HTTPS) is `p_act::service`'s. What is p-layer's is here: the four view tools, their arguments and
//! ratings, and what an approved call does: a `GET` of the daemon's route over its socket.

pub mod daemon;
pub mod run;
pub mod settings;

use std::path::PathBuf;

use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::service::answer::{ANSWER_CAP, Answer};
use p_act::service::outcome::Outcome;
use p_act::service::{Actions, Approved, Caller, Rejected, ToolSpec};

use crate::view::ThreadFilter;

/// The service's name in a call, the principal `player@<host>` and the MCP server name.
pub const SERVICE_NAME: &str = "player";

/// The service: the shared core with p-layer's actions.
pub type Service = p_act::service::Service<PlayerActions>;

/// The threads view's filter keys, as the route takes them (`unit` is refused there: not built).
pub const FILTER_KEYS: [&str; 4] = ["kind", "cpu", "policy", "text"];

/// The longest one filter parameter is, `key=value`, in bytes.
pub const FILTER_PARAM_MAX: usize = 128;

const INSTRUCTIONS: &str = "Each tool is one read-only view of this machine's player daemon: CPUs, threads, IRQs, kernel parameters. A call may need your person's approval and then waits for it until its deadline. \
The first text content of a result is an outcome: declined and refused are decisions, do not repeat the call unchanged; refused with try-later may be asked again later; expired and unavailable mean nothing happened.";

/// One view: its action, the daemon's route, its rating and what it says.
struct View {
    action: &'static str,
    route: &'static str,
    rating: Rating,
    title: &'static str,
    summary: &'static str,
}

/// What every local account may see through the daemon's 0666 socket.
const OPEN: Rating = Rating::HARMLESS;
/// Command lines of every process: as probe's `rt procs`.
const INTERNAL: Rating = Rating::new(Exposure::Internal, Damage::None, Disruption::None);

const VIEWS: [View; 4] = [
    View {
        action: "player host",
        route: "/api/host",
        rating: OPEN,
        title: "player host",
        summary: "CPUs with their role and load, load average, isolation and its sources",
    },
    View {
        action: "player threads",
        route: "/api/threads",
        rating: INTERNAL,
        title: "player threads",
        summary: "every thread with policy, priority, nice, CPUs, rates and its process's command line; \
                  parameters key=value with key kind, cpu, policy or text, each at most once",
    },
    View {
        action: "player irqs",
        route: "/api/irqs",
        rating: OPEN,
        title: "player irqs",
        summary: "interrupts with chip, devices, affinity, rates per CPU and IRQ threads",
    },
    View {
        action: "player kernel",
        route: "/api/kernel",
        rating: OPEN,
        title: "player kernel",
        summary: "kernel command line parameters, isolation, RT throttling, irqbalance",
    },
];

fn word(rating: Rating) -> [&'static str; 3] {
    [
        match rating.exposure {
            Exposure::Open => "open",
            Exposure::Internal => "internal",
            Exposure::Secret => "secret",
        },
        match rating.damage {
            Damage::None => "none",
            Damage::Recoverable => "recoverable",
            Damage::Lasting => "lasting",
        },
        match rating.disruption {
            Disruption::None => "none",
            Disruption::Brief => "brief",
            Disruption::Outage => "outage",
        },
    ]
}

fn tool_specs() -> Vec<ToolSpec> {
    VIEWS
        .iter()
        .map(|view| {
            let [exposure, damage, disruption] = word(view.rating);
            let threads = view.action == "player threads";
            ToolSpec {
                action: view.action.into(),
                title: view.title.into(),
                description: format!(
                    "Rated (worst case): exposure {exposure}, damage {damage}, disruption {disruption}. {}. Read-only. \
                     Your person may be asked; the call waits until its deadline.",
                    view.summary
                ),
                rating: view.rating,
                // Names of processes, devices and boot parameters are chosen by whoever runs or configures them.
                host_text: true,
                max_params: if threads { FILTER_KEYS.len() } else { 0 },
                param_max_len: FILTER_PARAM_MAX,
                param_pattern: threads.then(|| "^(kind|cpu|policy|text)=.+$".to_owned()),
                positions: Vec::new(),
                min_params: 0,
            }
        })
        .collect()
}

fn view(action: &str) -> Option<&'static View> {
    VIEWS.iter().find(|view| view.action == action)
}

/// The query string of the threads route for `params` (`key=value` each), or why not. The route's own reader decides
/// last, so the service takes exactly what the daemon takes and nothing more: no key twice, no empty value, a text with
/// no control character or bidirectional mark.
///
/// # Errors
/// The rule broken, without the value.
pub fn thread_query(params: &[String]) -> Result<String, String> {
    if params.len() > FILTER_KEYS.len() {
        return Err("more parameters than filter keys".into());
    }
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for param in params {
        if param.len() > FILTER_PARAM_MAX {
            return Err("a parameter is too long".into());
        }
        let Some((key, value)) = param.split_once('=') else {
            return Err("a parameter is not key=value".into());
        };
        if !FILTER_KEYS.contains(&key) {
            return Err("a key is not kind, cpu, policy or text".into());
        }
        if pairs.iter().any(|(seen, _)| *seen == key) {
            return Err("a key is given twice".into());
        }
        if value.is_empty() || p_ermit::text::check(value).is_err() {
            return Err("a value is empty or has a character that is not allowed".into());
        }
        pairs.push((key, value));
    }
    let query = serde_urlencoded::to_string(&pairs).map_err(|_| "the filter cannot be written".to_owned())?;
    ThreadFilter::parse(&query)?;
    Ok(query)
}

/// The daemon's route for an action and its parameters.
fn route(action: &str, params: &[String]) -> Option<String> {
    let view = view(action)?;
    if view.action != "player threads" {
        return params.is_empty().then(|| view.route.to_owned());
    }
    let query = thread_query(params).ok()?;
    Some(if query.is_empty() { view.route.to_owned() } else { format!("{}?{query}", view.route) })
}

/// The four views, read from the daemon's socket.
pub struct PlayerActions {
    /// The daemon's Unix socket.
    pub socket: PathBuf,
    tools: Vec<ToolSpec>,
}

impl PlayerActions {
    #[must_use]
    pub fn new(socket: PathBuf) -> Self {
        Self { socket, tools: tool_specs() }
    }
}

/// How long the daemon may take for one view, at most.
pub const DAEMON_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

impl Actions for PlayerActions {
    fn name(&self) -> &str {
        SERVICE_NAME
    }

    fn catalogue(&self) -> &[ToolSpec] {
        &self.tools
    }

    fn instructions(&self) -> &str {
        INSTRUCTIONS
    }

    fn arguments_ok(&self, action: &str, params: &[String]) -> bool {
        route(action, params).is_some()
    }

    fn rate(&self, _caller: &Caller, action: &str, _params: &[String]) -> Result<Rating, Rejected> {
        view(action).map(|view| view.rating).ok_or_else(|| Rejected::Invalid("unknown action".into()))
    }

    fn perform(
        &self,
        _caller: &Caller,
        _approved: Approved,
        _call_id: &str,
        until: i64,
        action: &str,
        params: &[String],
    ) -> (Outcome, String) {
        let Some(path) = route(action, params) else {
            return (Outcome::Unavailable, "route:none".into());
        };
        let now = p_act::Timestamp::now().map_or(0, p_act::Timestamp::unix);
        let left = u64::try_from(until.saturating_sub(now)).unwrap_or(0).max(1);
        let timeout = DAEMON_TIMEOUT.min(std::time::Duration::from_secs(left));
        let at = self.socket.display();
        match daemon::get(&self.socket, &path, timeout) {
            Err(why) => (Outcome::Failed, format!("daemon:{at}:{why}")),
            Ok(reply) if reply.status != 200 => {
                (Outcome::Failed, format!("daemon:{at}:status:{}:{}", reply.status, reply.check()))
            }
            Ok(reply) => {
                let mut out = Vec::new();
                let mut answer = Answer::new(&mut out, ANSWER_CAP);
                let _ = answer.record_line(reply.body.trim_end());
                let _ = answer.finish();
                if let Some(cause) = answer.failure() {
                    return (Outcome::Failed, format!("answer:{cause}"));
                }
                (Outcome::Done { rc: 0, answer: String::from_utf8_lossy(&out).into_owned() }, "done".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(params: &[&str]) -> Vec<String> {
        params.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_catalogue_lists_exactly_the_four_views_and_passes_the_shared_check() {
        let actions = PlayerActions::new("/run/p-layer/p-layer.sock".into());
        let names: Vec<String> = actions.catalogue().iter().map(ToolSpec::tool_name).collect();
        assert_eq!(names, ["player_host", "player_threads", "player_irqs", "player_kernel"]);
        actions.check_catalogue().unwrap();
        assert!(
            actions
                .catalogue()
                .iter()
                .all(|tool| tool.rating.damage == Damage::None && !tool.rating.needs_confirmation())
        );
    }

    #[test]
    fn the_threads_view_takes_the_routes_filter_and_nothing_else() {
        let actions = PlayerActions::new("/s".into());
        for good in [&[][..], &["kind=irq"], &["cpu=3", "policy=fifo", "text=lan 0", "kind=user"]] {
            assert!(actions.arguments_ok("player threads", &strings(good)), "{good:?}");
        }
        for bad in [
            &["unit=a.service"][..],
            &["kind=irq", "kind=user"],
            &["kind=nonsense"],
            &["cpu=x"],
            &["policy="],
            &["text"],
            &["text=a\u{202e}b"],
            &["owner=jan"],
            &["kind=irq", "cpu=1", "policy=rr", "text=a", "text=b"],
        ] {
            assert!(!actions.arguments_ok("player threads", &strings(bad)), "{bad:?}");
        }
        let long = format!("text={}", "a".repeat(FILTER_PARAM_MAX));
        assert!(!actions.arguments_ok("player threads", &[long]));
        assert_eq!(route("player threads", &strings(&["text=a&cpu=1"])).unwrap(), "/api/threads?text=a%26cpu%3D1");
        for other in ["player host", "player irqs", "player kernel"] {
            assert!(actions.arguments_ok(other, &[]));
            assert!(!actions.arguments_ok(other, &strings(&["kind=irq"])), "{other}");
        }
        assert!(!actions.arguments_ok("player tune", &[]));
    }
}
