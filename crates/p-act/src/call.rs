//! The call: what an agent asks for, signed by the agent (formats section 3).

use crate::error::ParseError;
use crate::hash::Document;
use crate::object::{Object, check_bytes};
use crate::text;
use crate::time::Timestamp;
use serde::Serialize;
use std::fmt;

/// A call is at most 16 KiB.
pub const MAX_BYTES: usize = 16 * 1024;
/// At most this many parameters.
pub const MAX_PARAMS: usize = 64;
/// Each parameter is at most this many bytes.
pub const MAX_PARAM_BYTES: usize = 512;
/// The claim is at most this many characters.
pub const MAX_CLAIM_CHARS: usize = 200;

/// All parameters of a call together are shown up to this many characters (not bytes).
pub const MAX_PARAMS_SHOWN_CHARS: usize = 2000;

/// The three names a prompt for the call carries (the service's name, its host and the action) are together at most
/// this many characters, counted as shown (not bytes): the budget of what a presence prompt can hold is 300 characters,
/// of which the key holder's fixed words take at most 40 and these three the rest, with room to spare.
pub const MAX_PROMPT_NAMES_CHARS: usize = 240;

/// Why a call cannot be shown to a person as it is. The reason is for the caller's log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotShowable {
    /// The parameters together are longer than [`MAX_PARAMS_SHOWN_CHARS`] characters.
    #[error("the parameters are {chars} characters together, at most {limit} can be shown")]
    ParamsTooLong { chars: usize, limit: usize },
    /// The service's name, its host and the action are together longer than [`MAX_PROMPT_NAMES_CHARS`] characters:
    /// a prompt for them would not fit, and what does not fit is refused, never cut.
    #[error("the service, host and action names are {chars} characters together, at most {limit} can be shown")]
    NamesTooLong { chars: usize, limit: usize },
    /// A field holds a control character or a bidirectional mark. A parsed [`Call`] cannot, so this is
    /// only a guard against a call that did not come from the parser.
    #[error("the field `{0}` has a control or bidirectional character")]
    Unclean(&'static str),
}

/// A UUID, version 4, lower case with hyphens, that the agent made for one call.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallId(String);

impl CallId {
    /// `s` as the identifier of a call, or why it is not one.
    pub fn parse(s: &str) -> Result<CallId, ParseError> {
        let bad = || ParseError::MalformedUuid(s.to_owned());
        let b = s.as_bytes();
        if b.len() != 36 {
            return Err(bad());
        }
        for (i, &c) in b.iter().enumerate() {
            let ok = match i {
                8 | 13 | 18 | 23 => c == b'-',
                14 => c == b'4',
                19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
                _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
            };
            if !ok {
                return Err(bad());
            }
        }
        Ok(CallId(s.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The service a call names: its name on a host. Its principal for the
/// request's signature is `<name>@<host>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ServiceId {
    /// The host's name as the site project has it.
    pub host: String,
    /// The service's name on that host: `[a-z][a-z0-9-]*`.
    pub name: String,
}

impl ServiceId {
    /// The name the request's signature is verified under: `<name>@<host>`.
    #[must_use]
    pub fn principal(&self) -> String {
        format!("{}@{}", self.name, self.host)
    }
}

/// What a call says, without the bytes. To write a new call, fill this in and
/// give it to [`Call::compose`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContent {
    pub id: CallId,
    /// After this the call, and the request made from it, is void.
    pub deadline: Timestamp,
    pub service: ServiceId,
    /// Lower-case words separated by single spaces, in the service's own words.
    pub action: String,
    /// The action's parameters in the order the service defines.
    pub params: Vec<String>,
    /// What the agent says about its reasons. Shown as the agent's claim, never acted on.
    pub claim: Option<String>,
}

/// A parsed call, with the bytes it was parsed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    bytes: Vec<u8>,
    content: CallContent,
}

#[derive(Serialize)]
struct Wire<'a> {
    v: u8,
    #[serde(rename = "type")]
    kind: &'a str,
    id: &'a str,
    deadline: String,
    service: &'a ServiceId,
    action: &'a str,
    params: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    claim: Option<&'a str>,
}

impl Call {
    /// Parse and validate `bytes`; the call owns them from now on.
    pub fn parse(bytes: impl Into<Vec<u8>>) -> Result<Call, ParseError> {
        let bytes = bytes.into();
        let content = parse_content(&bytes)?;
        Ok(Call { bytes, content })
    }

    /// Write a new call: its bytes are produced here, once, and checked by
    /// the same parser that reads every other call.
    pub fn compose(content: &CallContent) -> Result<Call, ParseError> {
        let wire = Wire {
            v: 1,
            kind: "call",
            id: content.id.as_str(),
            deadline: content.deadline.to_string(),
            service: &content.service,
            action: &content.action,
            params: &content.params,
            claim: content.claim.as_deref(),
        };
        // Serialising plain strings and numbers cannot fail.
        let bytes = serde_json::to_vec(&wire).map_err(|e| ParseError::NotJson(e.to_string()))?;
        Call::parse(bytes)
    }

    /// Whether every field of this call can be shown to a person whole, as it is (R9): the one place that
    /// decides it, for pledge (which refuses a call that cannot be shown), for a service (which refuses
    /// such a call itself before it asks anybody) and the broker.
    ///
    /// A field is shown whole up to the formats' limit for it, which parsing has enforced: `action` as
    /// parsed, each parameter up to 512 bytes, `claim` up to 200 characters. What this adds is that all
    /// service's name, host and action together are at most [`MAX_PROMPT_NAMES_CHARS`] (240) characters (the formats
    /// limit the host to 64 and leave the name and the action without a limit of their own, so this one can bite), and the
    /// parameters together are at most [`MAX_PARAMS_SHOWN_CHARS`] (2000) characters, counted as
    /// characters and not bytes. A control character or a bidirectional mark is refused at parsing, so
    /// this function cannot meet one in a parsed `Call`; it checks again all the same.
    pub fn showable(&self) -> Result<(), NotShowable> {
        let c = &self.content;
        let fields: [(&'static str, &str); 4] = [
            ("host", &c.service.host),
            ("name", &c.service.name),
            ("action", &c.action),
            ("claim", c.claim.as_deref().unwrap_or("")),
        ];
        for (name, value) in fields {
            if text::check(name, value).is_err() {
                return Err(NotShowable::Unclean(name));
            }
        }
        if c.params.iter().any(|p| text::check("params", p).is_err()) {
            return Err(NotShowable::Unclean("params"));
        }
        let names: usize = [&c.service.host, &c.service.name, &c.action].iter().map(|n| n.chars().count()).sum();
        if names > MAX_PROMPT_NAMES_CHARS {
            return Err(NotShowable::NamesTooLong { chars: names, limit: MAX_PROMPT_NAMES_CHARS });
        }
        let chars: usize = c.params.iter().map(|p| p.chars().count()).sum();
        if chars > MAX_PARAMS_SHOWN_CHARS {
            return Err(NotShowable::ParamsTooLong { chars, limit: MAX_PARAMS_SHOWN_CHARS });
        }
        Ok(())
    }

    #[must_use]
    pub fn content(&self) -> &CallContent {
        &self.content
    }

    #[must_use]
    pub fn id(&self) -> &CallId {
        &self.content.id
    }

    #[must_use]
    pub fn deadline(&self) -> Timestamp {
        self.content.deadline
    }

    #[must_use]
    pub fn service(&self) -> &ServiceId {
        &self.content.service
    }

    #[must_use]
    pub fn action(&self) -> &str {
        &self.content.action
    }

    #[must_use]
    pub fn params(&self) -> &[String] {
        &self.content.params
    }

    #[must_use]
    pub fn claim(&self) -> Option<&str> {
        self.content.claim.as_deref()
    }
}

impl Document for Call {
    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn parse_content(bytes: &[u8]) -> Result<CallContent, ParseError> {
    let mut o = Object::parse(check_bytes(bytes, MAX_BYTES)?, "")?;
    o.take_header("call")?;
    let id = CallId::parse(&o.take_string("id")?)?;
    let deadline = o.take_string("deadline")?.parse()?;
    let mut s = o.take_object("service", "service.")?;
    let host = s.take_string("host")?;
    let name = s.take_string("name")?;
    s.finish()?;
    if !text::is_host_name(&host) {
        return Err(ParseError::MalformedHost(host));
    }
    if !text::is_service_name(&name) {
        return Err(ParseError::MalformedServiceName(name));
    }
    let action = o.take_string("action")?;
    if !text::is_action(&action) {
        return Err(ParseError::MalformedAction(action));
    }
    let params = o.take_strings("params")?;
    if params.len() > MAX_PARAMS {
        return Err(ParseError::TooManyParams { limit: MAX_PARAMS });
    }
    if let Some(index) = params.iter().position(|p| p.len() > MAX_PARAM_BYTES) {
        return Err(ParseError::ParamTooLong { index, limit: MAX_PARAM_BYTES });
    }
    let claim = o.take_optional_string("claim")?;
    if claim.as_ref().is_some_and(|c| c.chars().count() > MAX_CLAIM_CHARS) {
        return Err(ParseError::ClaimTooLong { limit: MAX_CLAIM_CHARS });
    }
    o.finish()?;
    Ok(CallContent { id, deadline, service: ServiceId { host, name }, action, params, claim })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const EXAMPLE: &str = r#"{"v":1,"type":"call","id":"3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11","deadline":"2026-11-11T15:06:05Z","service":{"host":"a.example","name":"probe"},"action":"rt procs","params":["pid=4711"],"claim":"checking why the control loop misses cycles"}"#;

    fn parse(s: &str) -> Result<Call, ParseError> {
        Call::parse(s.as_bytes())
    }

    fn replaced(from: &str, to: &str) -> String {
        assert!(EXAMPLE.contains(from), "{from}");
        EXAMPLE.replacen(from, to, 1)
    }

    #[test]
    fn parses_the_example_and_keeps_its_bytes() {
        let call = parse(EXAMPLE).unwrap();
        assert_eq!(call.as_bytes(), EXAMPLE.as_bytes());
        assert_eq!(call.id().as_str(), "3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11");
        assert_eq!(call.deadline().to_string(), "2026-11-11T15:06:05Z");
        assert_eq!(call.service().principal(), "probe@a.example");
        assert_eq!(call.action(), "rt procs");
        assert_eq!(call.params(), ["pid=4711"]);
        assert_eq!(call.claim(), Some("checking why the control loop misses cycles"));
    }

    #[test]
    fn what_is_signed_is_the_bytes_received_not_a_re_serialisation() {
        // Same content, different spacing and member order: the bytes stay as they came.
        let odd = r#"{ "type":"call", "v":1, "id":"3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11","deadline":"2026-11-11T15:06:05Z","service":{"name":"probe","host":"a.example"},"action":"rt procs","params":[]}"#;
        let call = parse(odd).unwrap();
        assert_eq!(call.as_bytes(), odd.as_bytes());
        assert_eq!(call.claim(), None);
        assert!(call.params().is_empty());
    }

    #[test]
    fn compose_round_trips() {
        let parsed = parse(EXAMPLE).unwrap();
        let composed = Call::compose(parsed.content()).unwrap();
        assert_eq!(composed.as_bytes(), EXAMPLE.as_bytes());
        assert_eq!(composed, parsed);
        let without_claim = CallContent { claim: None, ..parsed.content().clone() };
        let bytes = Call::compose(&without_claim).unwrap();
        assert!(!String::from_utf8_lossy(bytes.as_bytes()).contains("claim"));
        assert_eq!(Call::parse(bytes.as_bytes()).unwrap().content(), &without_claim);
    }

    #[test]
    fn compose_refuses_what_parse_refuses() {
        let mut content = parse(EXAMPLE).unwrap().content().clone();
        content.action = "Bad Action".into();
        assert!(matches!(Call::compose(&content), Err(ParseError::MalformedAction(_))));
        content.action = "ok".into();
        content.claim = Some("a\u{202e}b".into());
        assert!(matches!(Call::compose(&content), Err(ParseError::BidiMark(_))));
        content.claim = Some("quote \" and \\ and ü stay legal".into());
        assert!(Call::compose(&content).is_ok());
    }

    #[test]
    fn refuses_a_wrong_version_and_type() {
        assert_eq!(parse(&replaced(r#""v":1"#, r#""v":2"#)), Err(ParseError::UnsupportedVersion("2".into())));
        assert_eq!(parse(&replaced(r#""v":1"#, r#""v":1.0"#)), Err(ParseError::UnsupportedVersion("1.0".into())));
        assert!(matches!(parse(&replaced(r#""v":1"#, r#""v":"1""#)), Err(ParseError::WrongType { .. })));
        assert_eq!(
            parse(&replaced(r#""type":"call""#, r#""type":"request""#)),
            Err(ParseError::WrongDocumentType { expected: "call", found: "request".into() })
        );
        let no_v = EXAMPLE.replacen(r#""v":1,"#, "", 1);
        assert_eq!(parse(&no_v), Err(ParseError::MissingMember("v")));
    }

    #[test]
    fn refuses_unknown_missing_duplicate_and_mistyped_members() {
        assert_eq!(
            parse(&replaced(r#""action""#, r#""extra":1,"action""#)),
            Err(ParseError::UnknownMember("extra".into()))
        );
        assert_eq!(
            parse(&replaced(r#""name":"probe""#, r#""name":"probe","x":1"#)),
            Err(ParseError::UnknownMember("service.x".into()))
        );
        assert_eq!(parse(&replaced(r#""action":"rt procs","#, "")), Err(ParseError::MissingMember("action")));
        assert_eq!(
            parse(&replaced(r#""action":"rt procs""#, r#""action":"rt procs","action":"rt procs""#)),
            Err(ParseError::DuplicateMember("action".into()))
        );
        assert_eq!(
            parse(&replaced(r#""host":"a.example""#, r#""host":"a.example","host":"b""#)),
            Err(ParseError::DuplicateMember("service.host".into()))
        );
        assert!(matches!(
            parse(&replaced(r#""params":["pid=4711"]"#, r#""params":"pid=4711""#)),
            Err(ParseError::WrongType { .. })
        ));
        assert!(matches!(
            parse(&replaced(r#""params":["pid=4711"]"#, r#""params":[4711]"#)),
            Err(ParseError::WrongType { .. })
        ));
        assert!(matches!(
            parse(&replaced(r#""service":{"host":"a.example","name":"probe"}"#, r#""service":"probe""#)),
            Err(ParseError::WrongType { .. })
        ));
        assert_eq!(
            parse(&replaced(r#""claim":"checking why the control loop misses cycles""#, r#""claim":null"#))
                .unwrap_err(),
            ParseError::WrongType { member: "claim".into(), expected: "a string" }
        );
    }

    #[test]
    fn refuses_what_is_not_one_json_object_on_one_line() {
        for bad in ["", "[]", "1", "null", "{", &format!("{EXAMPLE}x"), &format!("{EXAMPLE}{EXAMPLE}")] {
            assert!(matches!(parse(bad), Err(ParseError::NotJson(_))), "{bad:?}");
        }
        assert_eq!(parse(&format!("{EXAMPLE}\n")), Err(ParseError::LineBreak));
        assert_eq!(parse(&EXAMPLE.replacen("{", "{\r", 1)), Err(ParseError::LineBreak));
        assert_eq!(Call::parse([&[0xEF, 0xBB, 0xBF][..], EXAMPLE.as_bytes()].concat()), Err(ParseError::ByteOrderMark));
        assert_eq!(Call::parse([EXAMPLE.as_bytes(), &[0xFF]].concat()), Err(ParseError::NotUtf8));
    }

    #[test]
    fn refuses_control_characters_and_bidi_marks_in_any_string() {
        assert_eq!(parse(&replaced("checking", r"che\u0000cking")), Err(ParseError::ControlCharacter("claim".into())));
        assert_eq!(parse(&replaced("checking", r"che\ncking")), Err(ParseError::ControlCharacter("claim".into())));
        assert_eq!(parse(&replaced("checking", r"che\u0085cking")), Err(ParseError::ControlCharacter("claim".into())));
        assert_eq!(parse(&replaced("checking", r"che\u202ecking")), Err(ParseError::BidiMark("claim".into())));
        assert_eq!(parse(&replaced("pid=4711", r"pid\u007f")), Err(ParseError::ControlCharacter("params".into())));
        assert_eq!(parse(&replaced("pid=4711", r"pid\u2066")), Err(ParseError::BidiMark("params".into())));
        assert_eq!(parse(&replaced("rt procs", r"rt\u0009procs")), Err(ParseError::ControlCharacter("action".into())));
        assert_eq!(parse(&replaced("a.example", r"a\u200e.example")), Err(ParseError::BidiMark("service.host".into())));
        assert_eq!(parse(&replaced("probe", r"pr\u0001obe")), Err(ParseError::ControlCharacter("service.name".into())));
        assert_eq!(parse(&replaced("3f2b6c1e", r"3f2b6c1\u200f")), Err(ParseError::BidiMark("id".into())));
    }

    #[test]
    fn refuses_malformed_ids_times_names_and_actions() {
        for bad in [
            "3F2B6C1E-8A57-4D0E-9B1A-5C2E7D9F0A11",
            "3f2b6c1e-8a57-1d0e-9b1a-5c2e7d9f0a11",
            "3f2b6c1e-8a57-4d0e-cb1a-5c2e7d9f0a11",
            "3f2b6c1e8a574d0e9b1a5c2e7d9f0a11",
            "3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a1",
            "3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a1g",
            "",
            "{3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11}",
        ] {
            assert_eq!(
                parse(&replaced("3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11", bad)),
                Err(ParseError::MalformedUuid(bad.into())),
                "{bad}"
            );
        }
        assert_eq!(
            parse(&replaced("2026-11-11T15:06:05Z", "2026-11-11 15:06:05")),
            Err(ParseError::MalformedTime("2026-11-11 15:06:05".into()))
        );
        assert!(parse(&replaced("a.example", &"h".repeat(64))).is_ok());
        assert!(matches!(parse(&replaced("a.example", &"h".repeat(65))), Err(ParseError::MalformedHost(_))));
        assert!(matches!(parse(&replaced("a.example", "a example")), Err(ParseError::MalformedHost(_))));
        assert!(matches!(parse(&replaced("a.example", "")), Err(ParseError::MalformedHost(_))));
        assert!(matches!(parse(&replaced("a.example", "a@b")), Err(ParseError::MalformedHost(_))));
        assert!(matches!(parse(&replaced(r#""probe""#, r#""Probe""#)), Err(ParseError::MalformedServiceName(_))));
        assert!(matches!(parse(&replaced(r#""probe""#, r#""""#)), Err(ParseError::MalformedServiceName(_))));
        assert!(matches!(parse(&replaced("rt procs", "rt  procs")), Err(ParseError::MalformedAction(_))));
        assert!(matches!(parse(&replaced("rt procs", "Rt procs")), Err(ParseError::MalformedAction(_))));
        assert!(matches!(parse(&replaced("rt procs", "")), Err(ParseError::MalformedAction(_))));
    }

    #[test]
    fn enforces_the_limits() {
        let params = |n: usize| format!("[{}]", vec![r#""x""#; n].join(","));
        assert!(parse(&replaced(r#"["pid=4711"]"#, &params(MAX_PARAMS))).is_ok());
        assert_eq!(
            parse(&replaced(r#"["pid=4711"]"#, &params(MAX_PARAMS + 1))),
            Err(ParseError::TooManyParams { limit: 64 })
        );

        let param = |n: usize| format!(r#"["{}"]"#, "p".repeat(n));
        assert!(parse(&replaced(r#"["pid=4711"]"#, &param(512))).is_ok());
        assert_eq!(
            parse(&replaced(r#"["pid=4711"]"#, &param(513))),
            Err(ParseError::ParamTooLong { index: 0, limit: 512 })
        );
        // The limit is in bytes: 257 two-byte characters are 514.
        assert!(matches!(
            parse(&replaced(r#"["pid=4711"]"#, &format!(r#"["{}"]"#, "ü".repeat(257)))),
            Err(ParseError::ParamTooLong { .. })
        ));

        let claim = |s: String| replaced("checking why the control loop misses cycles", &s);
        assert!(parse(&claim("c".repeat(200))).is_ok());
        assert!(parse(&claim("ü".repeat(200))).is_ok(), "200 characters, 400 bytes");
        assert_eq!(parse(&claim("c".repeat(201))), Err(ParseError::ClaimTooLong { limit: 200 }));

        // 16 KiB in all, filled with parameters (each has its own limit).
        let with_params = |items: &[String]| {
            replaced(
                r#"["pid=4711"]"#,
                &format!("[{}]", items.iter().map(|p| format!(r#""{p}""#)).collect::<Vec<_>>().join(",")),
            )
        };
        let room = MAX_BYTES - with_params(&[]).len();
        let full = (room - 2) / 515;
        let mut items = vec!["p".repeat(512); full];
        items.push("p".repeat(room - 2 - full * 515));
        let at_limit = with_params(&items);
        assert_eq!(at_limit.len(), MAX_BYTES);
        assert!(parse(&at_limit).is_ok());
        items.push(String::new());
        items.last_mut().unwrap().push('p');
        let over = with_params(&items);
        assert!(over.len() > MAX_BYTES);
        assert_eq!(parse(&over), Err(ParseError::TooLarge { len: over.len(), limit: MAX_BYTES }));
    }

    #[test]
    fn showable_at_the_boundaries() {
        let with = |params: Vec<String>| {
            Call::compose(&CallContent { params, ..parse(EXAMPLE).unwrap().content().clone() }).unwrap()
        };
        assert_eq!(parse(EXAMPLE).unwrap().showable(), Ok(()));
        assert_eq!(with(vec![]).showable(), Ok(()));
        // 2000 characters in all, however they are spread; 2001 are too many.
        let spread = |n: usize| -> Vec<String> { (0..4).map(|i| "p".repeat(n / 4 + usize::from(i < n % 4))).collect() };
        assert_eq!(with(spread(2000)).showable(), Ok(()));
        assert_eq!(with(spread(2001)).showable(), Err(NotShowable::ParamsTooLong { chars: 2001, limit: 2000 }));
        assert_eq!(with(vec!["p".repeat(512); 3]).showable(), Ok(()), "1536 characters");
        assert_eq!(
            with(vec!["p".repeat(512); 4]).showable(),
            Err(NotShowable::ParamsTooLong { chars: 2048, limit: 2000 })
        );
        // Characters, not bytes: 2000 two-byte characters are 4000 bytes and fit; one more does not.
        let two_byte =
            |n: usize| -> Vec<String> { (0..8).map(|i| "\u{e9}".repeat(n / 8 + usize::from(i < n % 8))).collect() };
        assert_eq!(with(two_byte(2000)).showable(), Ok(()));
        assert_eq!(with(two_byte(2001)).showable(), Err(NotShowable::ParamsTooLong { chars: 2001, limit: 2000 }));
        // Three- and four-byte characters count once as well (a parameter is at most 512 bytes: 170 and 128 of them).
        let wide = |c: &str, n: usize| -> Vec<String> {
            (0..16).map(|i| c.repeat(n / 16 + usize::from(i < n % 16))).collect()
        };
        assert_eq!(with(wide("\u{65e5}", 2000)).showable(), Ok(()));
        assert_eq!(
            with(wide("\u{65e5}", 2001)).showable(),
            Err(NotShowable::ParamsTooLong { chars: 2001, limit: 2000 })
        );
        assert_eq!(with(wide("\u{1f600}", 2000)).showable(), Ok(()));
        assert_eq!(
            with(wide("\u{1f600}", 2001)).showable(),
            Err(NotShowable::ParamsTooLong { chars: 2001, limit: 2000 })
        );
        // 64 parameters, the most a call may have: 2000 characters in all is shown, 2001 is not.
        let sixty_four = |total: usize| -> Vec<String> {
            (0..64).map(|i| "x".repeat(total / 64 + usize::from(i < total % 64))).collect()
        };
        assert_eq!(with(sixty_four(2000)).params().len(), 64);
        assert_eq!(with(sixty_four(2000)).showable(), Ok(()));
        assert_eq!(with(sixty_four(2001)).showable(), Err(NotShowable::ParamsTooLong { chars: 2001, limit: 2000 }));
        assert_eq!(with(sixty_four(64)).showable(), Ok(()));
        // Empty parameters count as nothing; the claim and the action are not part of the sum.
        assert_eq!(with(vec![String::new(); 64]).showable(), Ok(()));
        let long_claim = Call::compose(&CallContent {
            claim: Some("c".repeat(200)),
            params: spread(2000),
            ..parse(EXAMPLE).unwrap().content().clone()
        })
        .unwrap();
        assert_eq!(long_claim.showable(), Ok(()));
        let message = with(spread(2001)).showable().unwrap_err().to_string();
        assert!(message.contains("2001") && message.contains("2000"), "{message}");
    }

    #[test]
    fn the_three_names_together_are_bounded_where_the_formats_do_not_bound_them() {
        let with = |host: &str, name: &str, action: &str| {
            let base = parse(EXAMPLE).unwrap().content().clone();
            Call::compose(&CallContent {
                service: ServiceId { host: host.into(), name: name.into() },
                action: action.into(),
                ..base
            })
            .unwrap()
        };
        let host = "h".repeat(64);
        // 64 + 100 + 76 = 240 fits however it is spread; one more does not.
        assert_eq!(with(&host, &"n".repeat(100), &"a".repeat(76)).showable(), Ok(()));
        assert_eq!(with(&host, &"n".repeat(175), "a").showable(), Ok(()));
        assert_eq!(
            with(&host, &"n".repeat(100), &"a".repeat(77)).showable(),
            Err(NotShowable::NamesTooLong { chars: 241, limit: 240 })
        );
        assert_eq!(with("a.b", "probe", "word ".repeat(46).trim_end()).showable(), Ok(()), "3+5+229");
        assert_eq!(
            with("a.b", &"s".repeat(240), "a").showable(),
            Err(NotShowable::NamesTooLong { chars: 244, limit: 240 })
        );
        let text = with(&host, &"n".repeat(100), &"a".repeat(77)).showable().unwrap_err().to_string();
        assert!(text.contains("241") && text.contains("240"), "{text}");
        // The example, and a call whose parameters are what is too long, are told apart.
        assert_eq!(parse(EXAMPLE).unwrap().showable(), Ok(()));
    }
}
