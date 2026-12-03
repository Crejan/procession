//! The catalogue `mail`: the mailbox `human` of one city, read and written with `gc mail` under the city's account. The
//! mailbox is never a parameter.
//!
//! gc runs by absolute path from an argument vector, with `--city` fixed, `--json` and an environment built here (no
//! variable from outside). A value is always bound to its option (`--to=<value>`) or stands after `--`.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::service::answer::{ANSWER_CAP, Answer};
use p_act::service::record::Record;
use p_act::service::{ParamSpec, ToolSpec};
use serde_json::Value;

use crate::runner::Ran;
use crate::{Catalogue, exec};

/// The catalogue's name.
pub const NAME: &str = "mail";
/// The one mailbox.
pub const HUMAN: &str = "human";

/// A message's identifier. gc gives no grammar for it (the store assigns it): a prefix and a suffix joined by `-`,
/// with further such parts (`<prefix>-wisp-<hash>`) and numbered children (`.1`).
pub const ID_PATTERN: &str = r"[A-Za-z0-9][A-Za-z0-9_]*(?:-[A-Za-z0-9_]+)+(?:\.[0-9]+)*";
/// An address: gc's grammar for an alias (`internal/session/names.go` of gc 1.5.1), which `human`, session names and
/// bead identifiers fit too.
pub const ADDRESS_PATTERN: &str = r"[A-Za-z0-9][A-Za-z0-9_.-]*(?:/[A-Za-z0-9][A-Za-z0-9_.-]*)*";
/// A subject: it begins with neither white space nor `-`. **This keeps the command safe, it does not only narrow it:**
/// gc 1.5.1 hands the subject to `bd create` as a word of its own, so bd reads one that begins with `-` as a flag
/// (`--title=...` replaces the subject; `--` turns gc's own flags into words).
pub const SUBJECT_PATTERN: &str = r"[^\s-].*";
/// A paragraph: not only white space and `-` (a body that is `-` alone is read by bd as "from stdin").
pub const PARAGRAPH_PATTERN: &str = r".*[^\s-].*";

/// The longest identifier or address, in bytes (gc's bound for an alias).
pub const NAME_MAX: usize = 64;
/// The longest subject, in bytes: the store refuses a longer title.
pub const SUBJECT_MAX: usize = 500;
/// The longest paragraph, in bytes: a parameter's bound.
pub const PARAGRAPH_MAX: usize = p_act::limits::MAX_PARAM_BYTES;

/// How long one run of gc may take.
pub const GC_LIMIT: Duration = Duration::from_secs(45);
/// The most gc may write.
const GC_OUTPUT_CAP: usize = 8 << 20;
/// The fields of a record that are a mail's content: a line of a body may be long.
const CONTENT: &[(&str, usize)] = &[("body", 64 * 1024)];

fn default_gc() -> PathBuf {
    "/usr/local/bin/gc".into()
}

/// The site values of the catalogue, as the settings give them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// The city's account, which gc runs as.
    pub account: String,
    /// That account's home directory: `HOME` of what the runner starts.
    pub home: PathBuf,
    /// The city's directory, given to gc as `--city`.
    pub city: PathBuf,
    #[serde(default = "default_gc")]
    pub gc: PathBuf,
}

impl Site {
    /// # Errors
    /// The member and the rule it breaks; never the value.
    pub fn check(&self) -> Result<(), String> {
        if !p_ermit::text::is_login(&self.account) || self.account == "root" {
            return Err("account: not a login other than root".into());
        }
        for (member, path) in [("home", &self.home), ("city", &self.city), ("gc", &self.gc)] {
            if !path.is_absolute() {
                return Err(format!("{member}: not an absolute path"));
            }
        }
        Ok(())
    }
}

/// The catalogue as switched on for one site.
pub struct Mail {
    site: Site,
    limit: Duration,
}

fn rating_words(rating: Rating) -> [&'static str; 3] {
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

/// A position a delegation may narrow.
fn position(name: &str, max_len: usize, pattern: &str) -> ParamSpec {
    ParamSpec { name: name.into(), max_len, pattern: Some(pattern.into()), narrowable: true }
}

/// `head`, then the body: one paragraph per trailing optional position, as many as a call can carry. The body is not
/// narrowable.
fn with_body(mut head: Vec<ParamSpec>) -> Vec<ParamSpec> {
    for n in 1..=p_act::limits::MAX_PARAMS - head.len() {
        let name = if n == 1 { "body".to_owned() } else { format!("body_{n}") };
        head.push(ParamSpec { narrowable: false, ..position(&name, PARAGRAPH_MAX, PARAGRAPH_PATTERN) });
    }
    head
}

/// The six tools. Each rating is the worst case, and the rating of every call of it.
#[must_use]
pub fn tools() -> Vec<ToolSpec> {
    use Damage::{None as Harmless, Recoverable};
    use Disruption::{Brief, None as Quiet};
    use Exposure::{Internal, Open};
    let tool = |action: &str, rating: Rating, host_text: bool, words: &str, required: usize, at: Vec<ParamSpec>| {
        let [exposure, damage, disruption] = rating_words(rating);
        ToolSpec {
            action: action.into(),
            title: action.into(),
            description: format!(
                "Rated: exposure {exposure}, damage {damage}, disruption {disruption}. {words} \
                 Your person may be asked; the call waits until its deadline."
            ),
            rating,
            host_text,
            max_params: at.len(),
            param_max_len: PARAGRAPH_MAX,
            param_pattern: None,
            positions: at,
            min_params: required,
        }
    };
    let id = || vec![position("id", NAME_MAX, ID_PATTERN)];
    let subject = || position("subject", SUBJECT_MAX, SUBJECT_PATTERN);
    let to = || position("to", NAME_MAX, ADDRESS_PATTERN);
    let read = Rating::new(Internal, Harmless, Quiet);
    let written = Rating::new(Open, Recoverable, Brief);
    vec![
        tool("mail inbox", read, true, "The unread mail of the city's mailbox human.", 0, Vec::new()),
        tool("mail peek", read, true, "One mail to human, left unread.", 1, id()),
        tool("mail read", Rating::new(Internal, Recoverable, Quiet), true, "One mail to human, marked read.", 1, id()),
        tool("mail mark read", Rating::new(Open, Recoverable, Quiet), false, "Marks one mail to human read.", 1, id()),
        tool(
            "mail send",
            written,
            false,
            "Sends a mail as human to one recipient: to, subject (not beginning with a space or -), then the body, one \
             paragraph per parameter.",
            2,
            with_body(vec![to(), subject()]),
        ),
        tool(
            "mail reply",
            written,
            false,
            "Replies as human to one mail to human: its id, to (which must be that mail's sender), subject, then the \
             body, one paragraph per parameter.",
            3,
            with_body([id(), vec![to(), subject()]].concat()),
        ),
    ]
}

/// The body of a mail from its paragraphs.
fn body(paragraphs: &[String]) -> String {
    paragraphs.join("\n\n")
}

/// The arguments of `gc` after `--city <dir>`, for each command the catalogue runs.
pub mod argv {
    use super::{HUMAN, body};

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[must_use]
    pub fn inbox() -> Vec<String> {
        words(&["mail", "inbox", "--json", "--", HUMAN])
    }

    /// `peek`, `read` or `mark-read` of one message.
    #[must_use]
    pub fn of(command: &str, id: &str) -> Vec<String> {
        words(&["mail", command, "--json", "--", id])
    }

    #[must_use]
    pub fn send(to: &str, subject: &str, paragraphs: &[String]) -> Vec<String> {
        let mut argv = words(&["mail", "send", "--json"]);
        argv.extend([
            format!("--from={HUMAN}"),
            format!("--to={to}"),
            format!("--subject={subject}"),
            format!("--message={}", body(paragraphs)),
        ]);
        argv
    }

    /// gc's `reply` has no `--from`: it takes the sender from the environment, which has none of its variables here.
    #[must_use]
    pub fn reply(id: &str, subject: &str, paragraphs: &[String]) -> Vec<String> {
        let mut argv = words(&["mail", "reply", "--json"]);
        argv.extend([
            format!("--subject={subject}"),
            format!("--message={}", body(paragraphs)),
            "--".to_owned(),
            id.to_owned(),
        ]);
        argv
    }
}

/// A message as gc's `--json` gives it.
#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub body: String,
    pub created_at: String,
    pub read: bool,
    pub thread_id: Option<String>,
    pub reply_to: Option<String>,
}

impl Message {
    fn parse(value: &Value) -> Option<Message> {
        let text = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        Some(Message {
            id: text("id")?,
            from: text("from")?,
            to: text("to")?,
            subject: text("subject")?,
            body: text("body")?,
            created_at: text("created_at")?,
            read: value.get("read")?.as_bool()?,
            thread_id: text("thread_id"),
            reply_to: text("reply_to"),
        })
    }

    fn record(&self) -> Record {
        let lines: Vec<&str> = self.body.split('\n').collect();
        Record::new("message")
            .str("id", &self.id)
            .str("from", &self.from)
            .str("to", &self.to)
            .str("subject", &self.subject)
            .str("created_at", &self.created_at)
            .bool("read", self.read)
            .opt_str("thread_id", self.thread_id.as_deref())
            .opt_str("reply_to", self.reply_to.as_deref())
            .strs("body", &lines)
    }
}

/// gc's `--json` result: one object of schema version 1 that says `ok`, with no key twice. Its form is gc's and can
/// change with a release of gc: what is not understood is a fault, never passed on.
fn document(stdout: &[u8]) -> Option<Value> {
    let value = p_ermit::json::parse_slice(stdout).ok()?;
    (value.get("schema_version")?.as_str()? == "1" && value.get("ok")?.as_bool()?).then_some(value)
}

/// The message of a `peek` or `read` of `id`: that one and no other.
fn one(result: &Value, id: &str) -> Option<Message> {
    Message::parse(result.get("message")?).filter(|m| m.id == id)
}

/// The messages of the inbox: every one is to human.
fn listed(result: &Value) -> Option<Vec<Message>> {
    let messages: Option<Vec<Message>> = result.get("messages")?.as_array()?.iter().map(Message::parse).collect();
    messages.filter(|all| all.iter().all(|m| m.to == HUMAN))
}

/// The identifier of what `send` or `reply` made: one message, and its identifier is one.
fn made(result: &Value, command: &str) -> Option<String> {
    if result.get("command")?.as_str()? != command || result.get("count")?.as_u64()? != 1 {
        return None;
    }
    let id = result.get("id")?.as_str()?;
    is_id(id).then(|| id.to_owned())
}

fn is_id(id: &str) -> bool {
    use p_act::pattern::{Bounds, WholeValue};
    id.len() <= NAME_MAX && WholeValue::compile(ID_PATTERN, Bounds::ENGINE).is_ok_and(|p| p.holds(id))
}

fn marked(result: &Value, id: &str) -> Option<()> {
    (result.get("command")?.as_str()? == "mail.mark-read" && result.get("id")?.as_str()? == id).then_some(())
}

/// The answer of `records`, through the rule for strings from outside, capped.
fn answer(records: &[Record], summary: bool) -> Ran {
    let mut out = Vec::new();
    let mut answer = Answer::new(&mut out, ANSWER_CAP);
    answer.set_content(CONTENT);
    for record in records {
        let _ = answer.record(record);
    }
    let _ = if summary {
        let count = records.len() as u64;
        answer.close(|c| Record::new("summary").num("messages", count).bool("truncated", c.truncated))
    } else {
        answer.finish()
    };
    match answer.failure() {
        Some(cause) => Ran::Failed(format!("answer:{cause}")),
        None => {
            drop(answer);
            Ran::Done(out)
        }
    }
}

/// Why a run of gc gave no result: not started, or started.
enum NoResult {
    NotStarted(String),
    Lost(String),
}

impl Mail {
    #[must_use]
    pub fn new(site: Site) -> Mail {
        Mail { site, limit: GC_LIMIT }
    }

    fn gc<T>(&self, args: &[String], read: impl FnOnce(&Value) -> Option<T>) -> Result<T, NoResult> {
        let command = args.get(1).map_or("?", String::as_str);
        let mut path = self.site.gc.parent().map_or_else(String::new, |d| format!("{}:", d.display()));
        path.push_str("/usr/local/bin:/usr/bin:/bin");
        let mut gc = Command::new(&self.site.gc);
        gc.arg("--city")
            .arg(&self.site.city)
            .args(args)
            .current_dir(&self.site.city)
            .env_clear()
            .env("HOME", &self.site.home)
            .env("PATH", path)
            .env("GC_DISABLE_USAGE_METRICS", "1");
        let out = exec::bounded(&mut gc, self.limit, GC_OUTPUT_CAP)
            .map_err(|e| NoResult::NotStarted(format!("gc {command}: not started: {e}")))?;
        let lost = |why: &str| NoResult::Lost(format!("gc {command}: {why}: {}", out.said()));
        if out.timed_out {
            return Err(lost("killed at the time limit"));
        }
        match out.code {
            Some(0) => {}
            Some(code) => return Err(lost(&format!("exit {code}"))),
            None => return Err(lost("ended by a signal")),
        }
        if out.over {
            return Err(lost("wrote more than is read"));
        }
        document(&out.stdout).as_ref().and_then(read).ok_or_else(|| lost("a result that is not understood"))
    }

    /// The verb's own command.
    fn command<T>(&self, args: &[String], read: impl FnOnce(&Value) -> Option<T>) -> Result<T, Ran> {
        self.gc(args, read).map_err(|e| match e {
            NoResult::NotStarted(why) => Ran::Unavailable(why),
            NoResult::Lost(why) => Ran::Failed(why),
        })
    }

    /// The message `id`, which must be to human: gc takes any message's identifier. Run before the verb's own command,
    /// so a failure here has changed nothing.
    fn to_human(&self, id: &str) -> Result<Message, Ran> {
        let message = self.gc(&argv::of("peek", id), |r| one(r, id)).map_err(|e| match e {
            NoResult::NotStarted(why) | NoResult::Lost(why) => Ran::Unavailable(why),
        })?;
        if message.to != HUMAN {
            return Err(Ran::Refused("the message is not to human".into()));
        }
        Ok(message)
    }

    fn verb(&self, verb: &str, params: &[String]) -> Result<Ran, Ran> {
        let done = |record: Record| answer(&[record], false);
        Ok(match (verb, params) {
            ("inbox", []) => {
                let messages = self.command(&argv::inbox(), listed)?;
                answer(&messages.iter().map(Message::record).collect::<Vec<_>>(), true)
            }
            ("peek", [id]) => {
                let message = self.command(&argv::of("peek", id), |r| one(r, id))?;
                if message.to != HUMAN {
                    return Err(Ran::Refused("the message is not to human".into()));
                }
                done(message.record())
            }
            ("read", [id]) => {
                self.to_human(id)?;
                let message = self.command(&argv::of("read", id), |r| one(r, id).filter(|m| m.to == HUMAN))?;
                done(message.record())
            }
            ("mark-read", [id]) => {
                self.to_human(id)?;
                self.command(&argv::of("mark-read", id), |r| marked(r, id))?;
                done(Record::new("marked-read").str("id", id))
            }
            ("send", [to, subject, paragraphs @ ..]) => {
                let new = self.command(&argv::send(to, subject, paragraphs), |r| made(r, "mail.send"))?;
                done(Record::new("sent").str("id", &new))
            }
            ("reply", [id, to, subject, paragraphs @ ..]) => {
                // The recipient is signed, shown and narrowed as a parameter; gc takes it from the mail replied to.
                if self.to_human(id)?.from != *to {
                    return Err(Ran::Refused("to is not the sender of the message replied to".into()));
                }
                let new = self.command(&argv::reply(id, subject, paragraphs), |r| made(r, "mail.reply"))?;
                // The reply is out: whatever the read-back says now is a failure of this call.
                let sender =
                    self.gc(&argv::of("peek", &new), |r| one(r, &new).map(|m| m.from)).map_err(|e| match e {
                        NoResult::NotStarted(why) | NoResult::Lost(why) => Ran::Failed(format!("read-back:{why}")),
                    })?;
                if sender != HUMAN {
                    return Err(Ran::Failed("read-back: the sender of the reply is not human".into()));
                }
                done(Record::new("sent").str("id", &new))
            }
            _ => Ran::Refused("no such verb".into()),
        })
    }
}

impl Catalogue for Mail {
    fn name(&self) -> &'static str {
        NAME
    }

    fn tools(&self) -> Vec<ToolSpec> {
        tools()
    }

    fn account(&self) -> &str {
        &self.site.account
    }

    fn rate(&self, action: &str, _params: &[String]) -> Option<Rating> {
        tools().into_iter().find(|t| t.action == action).map(|t| t.rating)
    }

    fn run(&self, verb: &str, params: &[String]) -> Ran {
        self.verb(verb, params).unwrap_or_else(|ran| ran)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accepted;
    use p_act::service::catalogue::check_catalogue;

    /// The catalogue as the operator decided it: reading is internal, marking read recoverable, sending and replying
    /// as human recoverable. And what a delegation may narrow: every named position, never the body.
    #[test]
    fn the_six_tools_and_their_ratings_are_the_decided_ones() {
        let tools = tools();
        check_catalogue(&tools).unwrap();
        let table: Vec<_> = tools
            .iter()
            .map(|t| {
                let named = t.positions.iter().filter(|p| p.narrowable).map(|p| p.name.as_str()).collect();
                (t.tool_name(), rating_words(t.rating), t.host_text, named, t.min_params)
            })
            .collect();
        let row = |name: &str, rating: [&'static str; 3], host_text, named: &[&'static str], least| {
            (name.to_owned(), rating, host_text, named.to_vec(), least)
        };
        assert_eq!(
            table,
            [
                row("mail_inbox", ["internal", "none", "none"], true, &[], 0),
                row("mail_peek", ["internal", "none", "none"], true, &["id"], 1),
                row("mail_read", ["internal", "recoverable", "none"], true, &["id"], 1),
                row("mail_mark_read", ["open", "recoverable", "none"], false, &["id"], 1),
                row("mail_send", ["open", "recoverable", "brief"], false, &["to", "subject"], 2),
                row("mail_reply", ["open", "recoverable", "brief"], false, &["id", "to", "subject"], 3),
            ]
        );
    }

    #[test]
    fn a_parameter_is_one_identifier_one_address_or_one_line_that_says_something() {
        let tools = tools();
        let takes = |action: &str, params: &[&str]| {
            let tool = tools.iter().find(|t| t.action == action).unwrap();
            accepted(tool, &params.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>())
        };
        for id in ["gc-1", "ws-wisp-j88mfw", "c-it-work-9.1"] {
            assert!(takes("mail read", &[id]), "{id}");
        }
        for id in ["", "gc", "-gc-1", "gc-1 gc-2", "gc-1,gc-2", "gc-1\n", "--all"] {
            assert!(!takes("mail read", &[id]), "{id:?}");
        }
        for to in ["human", "mayor", "gastown.mayor", "procession/gastown.nux"] {
            assert!(takes("mail send", &[to, "s"]), "{to}");
        }
        for to in ["", "--all", "mayor/", " mayor", "a b", "mayor,deacon", "a//b", &"a".repeat(NAME_MAX + 1)] {
            assert!(!takes("mail send", &[to, "s"]), "{to:?}");
        }
        assert!(takes("mail send", &["mayor", &"s".repeat(SUBJECT_MAX), "-x", "a paragraph"]));
        let long = "s".repeat(SUBJECT_MAX + 1);
        for bad in [
            &["mayor"][..],
            &["mayor", " "],
            &["mayor", "-x"],
            &["mayor", "--title=other"],
            &["mayor", " -x"],
            &["mayor", &long],
            &["mayor", "s", ""],
            &["mayor", "s", "-"],
        ] {
            assert!(!takes("mail send", bad), "{bad:?}");
        }
        assert!(!takes("mail send", &["mayor", "a\u{202e}b"]));
        assert!(!takes("mail inbox", &["human"]), "the mailbox is never a parameter");
    }
}
