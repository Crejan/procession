//! The strict reading of one JSON object, for the formats pledge reads that `p-act` has no type for
//! (`doc/approval-formats.md`, sections 1 and 2): one line, no repeated member at any depth, no unknown member, no
//! control character or bidirectional mark in a string. An error names the member and the rule, never a value.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::sign::{PublicKey, SignError};
use serde_json::{Map, Value};

use crate::agent::host_key::HostKey;

/// Why a document, its tag or its signature was refused.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    /// More bytes than the format allows.
    #[error("it is more than {0} bytes")]
    TooLarge(usize),
    /// A byte order mark, a line break, or not UTF-8.
    #[error("it is not one line of UTF-8 without a byte order mark")]
    NotOneLine,
    /// Not JSON, or an object with a member twice.
    #[error("{0}")]
    Json(p_ermit::json::JsonError),
    /// Not a JSON object.
    #[error("it is not one JSON object")]
    NotAnObject,
    /// A required member is not there.
    #[error("the member `{0}` is missing")]
    Missing(&'static str),
    /// A member the format does not have.
    #[error("an unknown member `{0}`")]
    Unknown(String),
    /// A member that breaks a rule.
    #[error("the member `{member}` is not {rule}")]
    Wrong {
        /// The member.
        member: &'static str,
        /// What it has to be.
        rule: &'static str,
    },
    /// What was typed is not a one-time code.
    #[error("a one-time code is 16 characters, A to Z and 2 to 7")]
    Code,
    /// The tag is not one made with this code for this kind of document.
    #[error("the tag does not verify under this one-time code")]
    Tag,
    /// The signature does not verify, or could not be made.
    #[error("the signature: {0}")]
    Signature(#[from] SignError),
}

pub(crate) fn wrong(member: &'static str, rule: &'static str) -> FormatError {
    FormatError::Wrong { member, rule }
}

/// The members of one object, taken by name; what is left over at [`finish`](Self::finish) is unknown.
pub(crate) struct Members(Map<String, Value>);

impl Members {
    pub(crate) fn parse(bytes: &[u8], limit: usize) -> Result<Self, FormatError> {
        if bytes.len() > limit {
            return Err(FormatError::TooLarge(limit));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| FormatError::NotOneLine)?;
        if text.starts_with('\u{FEFF}') || text.contains(['\n', '\r']) {
            return Err(FormatError::NotOneLine);
        }
        match p_ermit::json::parse(text).map_err(FormatError::Json)? {
            Value::Object(map) => Ok(Self(map)),
            _ => Err(FormatError::NotAnObject),
        }
    }

    /// As [`parse`](Self::parse), for what may end with one line feed.
    pub(crate) fn parse_line(bytes: &[u8], limit: usize) -> Result<Self, FormatError> {
        Self::parse(bytes.strip_suffix(b"\n").unwrap_or(bytes), limit)
    }

    fn take(&mut self, name: &'static str) -> Result<Value, FormatError> {
        self.0.remove(name).ok_or(FormatError::Missing(name))
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// The member `name` as it stands, if it is there: for a value of more than one shape.
    pub(crate) fn take_if_there(&mut self, name: &'static str) -> Option<Value> {
        self.0.remove(name)
    }

    /// `v` is 1 and `type` is `kind`.
    pub(crate) fn header(&mut self, kind: &str) -> Result<(), FormatError> {
        if self.take("v")?.as_u64() != Some(1) {
            return Err(wrong("v", "1"));
        }
        if self.string("type")? != kind {
            return Err(wrong("type", "this document's"));
        }
        Ok(())
    }

    pub(crate) fn object(&mut self, name: &'static str) -> Result<Self, FormatError> {
        match self.take(name)? {
            Value::Object(map) => Ok(Self(map)),
            _ => Err(wrong(name, "an object")),
        }
    }

    /// A whole number that is not negative.
    pub(crate) fn number(&mut self, name: &'static str) -> Result<u64, FormatError> {
        self.take(name)?.as_u64().ok_or_else(|| wrong(name, "a whole number"))
    }

    pub(crate) fn string(&mut self, name: &'static str) -> Result<String, FormatError> {
        self.text(name, |s| p_ermit::text::check(s).is_ok())
    }

    /// A PEM block: a string whose line feeds are allowed.
    pub(crate) fn pem(&mut self, name: &'static str) -> Result<String, FormatError> {
        self.text(name, clean_lines)
    }

    /// An array of exactly `N` strings, each as [`pem`](Self::pem) takes one.
    pub(crate) fn pems<const N: usize>(&mut self, name: &'static str) -> Result<[String; N], FormatError> {
        let rule = || wrong(name, "an array of the PEM certificates the format names, no more and no fewer");
        let Value::Array(items) = self.take(name)? else { return Err(rule()) };
        let items = items
            .into_iter()
            .map(|item| match item {
                Value::String(s) if clean_lines(&s) => Ok(s),
                _ => Err(rule()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        items.try_into().map_err(|_| rule())
    }

    fn text(&mut self, name: &'static str, clean: impl Fn(&str) -> bool) -> Result<String, FormatError> {
        match self.take(name)? {
            Value::String(s) if clean(&s) => Ok(s),
            Value::String(_) => Err(wrong(name, "free of control characters and bidirectional marks")),
            _ => Err(wrong(name, "a string")),
        }
    }

    /// A value that `parse` makes of the string.
    pub(crate) fn parsed<T>(
        &mut self,
        name: &'static str,
        rule: &'static str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<T, FormatError> {
        parse(&self.string(name)?).ok_or_else(|| wrong(name, rule))
    }

    /// A string that keeps to `rule`.
    pub(crate) fn name(
        &mut self,
        name: &'static str,
        rule: &'static str,
        keeps: impl Fn(&str) -> bool,
    ) -> Result<String, FormatError> {
        self.parsed(name, rule, |s| keeps(s).then(|| s.to_owned()))
    }

    pub(crate) fn base64(&mut self, name: &'static str) -> Result<Vec<u8>, FormatError> {
        self.parsed(name, "padded standard base64", |s| STANDARD.decode(s).ok())
    }

    /// An armoured signature, carried as the base64 of its bytes.
    pub(crate) fn signature(&mut self, name: &'static str) -> Result<String, FormatError> {
        Ok(p_act::sign::signature_from_base64(&self.string(name)?)?)
    }

    /// `<type> <base64>` and nothing after it, Ed25519 or ECDSA P-256.
    pub(crate) fn key(&mut self, name: &'static str) -> Result<PublicKey, FormatError> {
        self.parsed(name, "an Ed25519 or P-256 key line without a comment", |line| {
            let blob = STANDARD.decode(line.split_once(' ')?.1).ok()?;
            // `PublicKey` reads the type; `HostKey` that the blob is one whole key, so that equal keys are equal lines.
            HostKey::parse(&blob)?;
            PublicKey::parse(line).ok().filter(|key| key.to_string() == line)
        })
    }

    pub(crate) fn finish(self) -> Result<(), FormatError> {
        match self.0.into_iter().next() {
            Some((name, _)) => Err(FormatError::Unknown(crate::outside::bounded(&name, 64))),
            None => Ok(()),
        }
    }
}

/// Whether `text` is clean but for its line feeds.
fn clean_lines(text: &str) -> bool {
    text.split('\n').all(|line| p_ermit::text::check(line).is_ok())
}

/// Whether `name` is a site's name: `[a-z]([a-z0-9-]{0,30}[a-z0-9])?`.
pub(crate) fn is_site_name(name: &str) -> bool {
    name.len() <= 32 && crate::config::is_service_name(name) && !name.ends_with('-')
}
