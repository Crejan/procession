//! What preserve and its root helper say to each other: one request or reply per XPC message, as the bytes of one JSON
//! object (the member `frame` of `p_ermit::xpc`). A message carries a verb, a hold's number, a path the helper
//! made, or a code; never a sentence and never a path or name that the peer chose (`doc/helper-protocol.md`).

use p_ermit::json;
use serde_json::{Value, json};

/// The Mach service of the helper, and the identifier it is signed under.
pub const HELPER_IDENTIFIER: &str = "de.c-it-work.procession.preserve.helper";
/// The identifier preserve is signed under, which the helper demands of every peer.
pub const PRESERVE_IDENTIFIER: &str = "de.c-it-work.procession.preserve";
/// Where the package puts the helper (`doc/mvp-install.md`, the table of what the package installs).
pub const HELPER_PROGRAM: &str = "/usr/local/libexec/preserve/preserve-helper";
/// Where the helper mounts: a directory per user, a directory per hold.
pub const RUN_DIR: &str = "/private/var/run/de.c-it-work.procession.preserve.helper";
/// Where the helper records the snapshots it took.
pub const STATE_DIR: &str = "/private/var/db/de.c-it-work.procession.preserve.helper";
/// The volume that holds the people's files; the one a snapshot is taken of.
pub const DATA_VOLUME: &str = "/System/Volumes/Data";
/// The protocol's version, said by `status`.
pub const VERSION: u64 = 1;
/// The verbs, in the order `status` names them.
pub const VERBS: [&str; 3] = ["take", "release", "status"];
/// The largest request or reply the helper and its client read.
pub const MAX_MESSAGE: usize = 16 * 1024;

/// What a peer may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// A local snapshot of the Data volume, mounted read-only for this peer's user.
    Take,
    /// Unmount and remove the hold with this number.
    Release(u64),
    /// The holds of this peer's user, and what the helper can do.
    Status,
}

/// Why the helper did not do what was asked. The name is what crosses the connection and what the ledger keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// This user holds a snapshot already: one hold per user at a time.
    Busy,
    /// No hold of this number is this user's.
    NoSuchHold,
    /// A message that is not a request of the protocol.
    BadRequest,
    /// The peer runs as root, which the helper never serves.
    NotAllowed,
    /// Something is where the helper means to make its own directory, and the helper did not make it.
    UnexpectedPath,
    /// `tmutil` made no snapshot.
    SnapshotFailed,
    /// The snapshot was made and could not be mounted; it is removed again.
    MountFailed,
    /// `mount_apfs` was refused for want of Full Disk Access: the helper's own (hand check H3).
    HelperNeedsFullDiskAccess,
}

impl Code {
    /// The name on the wire and in the ledger.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Code::Busy => "busy",
            Code::NoSuchHold => "no-such-hold",
            Code::BadRequest => "bad-request",
            Code::NotAllowed => "not-allowed",
            Code::UnexpectedPath => "unexpected-path",
            Code::SnapshotFailed => "snapshot-failed",
            Code::MountFailed => "mount-failed",
            Code::HelperNeedsFullDiskAccess => "helper-needs-full-disk-access",
        }
    }

    /// The code of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Code> {
        [
            Code::Busy,
            Code::NoSuchHold,
            Code::BadRequest,
            Code::NotAllowed,
            Code::UnexpectedPath,
            Code::SnapshotFailed,
            Code::MountFailed,
            Code::HelperNeedsFullDiskAccess,
        ]
        .into_iter()
        .find(|code| code.name() == name)
    }
}

/// One hold as `status` and `take` name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub number: u64,
    /// The directory the snapshot is mounted on.
    pub path: String,
}

/// What the helper answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Taken(Hold),
    Released,
    Status { version: u64, verbs: Vec<String>, holds: Vec<Hold> },
    Refused(Code),
}

impl Request {
    /// The bytes of the request.
    #[must_use]
    pub fn encode(self) -> Vec<u8> {
        let value = match self {
            Request::Take => json!({"verb": "take"}),
            Request::Release(hold) => json!({"verb": "release", "hold": hold}),
            Request::Status => json!({"verb": "status"}),
        };
        value.to_string().into_bytes()
    }

    /// The request in `bytes`; `None` for anything that is not exactly one request: not one JSON object, a key
    /// twice, a verb the protocol lacks, a member the verb does not take, or a hold that is not a plain number.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Request> {
        if bytes.len() > MAX_MESSAGE {
            return None;
        }
        let Value::Object(members) = json::parse_slice(bytes).ok()? else { return None };
        let verb = members.get("verb")?.as_str()?;
        let only = |keys: &[&str]| members.keys().all(|key| keys.contains(&key.as_str()));
        match verb {
            "take" if only(&["verb"]) => Some(Request::Take),
            "status" if only(&["verb"]) => Some(Request::Status),
            "release" if only(&["verb", "hold"]) => Some(Request::Release(members.get("hold")?.as_u64()?)),
            _ => None,
        }
    }
}

impl Reply {
    /// The bytes of the reply.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let value = match self {
            Reply::Taken(hold) => json!({"ok": true, "hold": hold.number, "path": hold.path}),
            Reply::Released => json!({"ok": true}),
            Reply::Status { version, verbs, holds } => json!({
                "ok": true,
                "version": version,
                "verbs": verbs,
                "holds": holds.iter().map(|h| json!({"hold": h.number, "path": h.path})).collect::<Vec<_>>(),
            }),
            Reply::Refused(code) => json!({"ok": false, "code": code.name()}),
        };
        value.to_string().into_bytes()
    }

    /// The reply in `bytes`, for the request it answers; `None` for what is not a reply to it. The reply to `take`
    /// is a `Taken`, to `release` a `Released`, to `status` a `Status`, and any of them may be a refusal.
    #[must_use]
    pub fn parse(bytes: &[u8], to: Request) -> Option<Reply> {
        if bytes.len() > MAX_MESSAGE {
            return None;
        }
        let Value::Object(members) = json::parse_slice(bytes).ok()? else { return None };
        if !members.get("ok")?.as_bool()? {
            let code = Code::from_name(members.get("code")?.as_str()?)?;
            return (members.len() == 2).then_some(Reply::Refused(code));
        }
        let hold = |value: &Value| {
            let number = value.get("hold")?.as_u64()?;
            let path = value.get("path")?.as_str()?.to_owned();
            Some(Hold { number, path })
        };
        match to {
            Request::Take => {
                (members.len() == 3).then(|| hold(&Value::Object(members.clone()))).flatten().map(Reply::Taken)
            }
            Request::Release(_) => (members.len() == 1).then_some(Reply::Released),
            Request::Status => {
                let verbs = members
                    .get("verbs")?
                    .as_array()?
                    .iter()
                    .map(|v| v.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?;
                let holds = members.get("holds")?.as_array()?.iter().map(hold).collect::<Option<Vec<_>>>()?;
                Some(Reply::Status { version: members.get("version")?.as_u64()?, verbs, holds })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_exactly_one_verb_with_the_members_it_takes() {
        for request in [Request::Take, Request::Status, Request::Release(7)] {
            assert_eq!(Request::parse(&request.encode()), Some(request));
        }
        for bad in [
            &b""[..],
            b"[]",
            b"{}",
            b"{\"verb\":\"mount\"}",
            b"{\"verb\":\"take\",\"path\":\"/\"}",
            b"{\"verb\":\"take\",\"verb\":\"take\"}",
            b"{\"verb\":\"release\"}",
            b"{\"verb\":\"release\",\"hold\":-1}",
            b"{\"verb\":\"release\",\"hold\":\"1\"}",
            b"{\"verb\":\"release\",\"hold\":1.5}",
            b"{\"verb\":\"status\"} {\"verb\":\"status\"}",
        ] {
            assert_eq!(Request::parse(bad), None, "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(Request::parse(&vec![b' '; MAX_MESSAGE + 1]), None);
    }

    #[test]
    fn a_reply_is_read_only_as_the_answer_to_the_request_it_follows() {
        let hold = Hold { number: 3, path: "/run/u/3".to_owned() };
        let status =
            Reply::Status { version: VERSION, verbs: VERBS.map(str::to_owned).to_vec(), holds: vec![hold.clone()] };
        for (request, reply) in [
            (Request::Take, Reply::Taken(hold)),
            (Request::Release(3), Reply::Released),
            (Request::Status, status),
            (Request::Take, Reply::Refused(Code::Busy)),
            (Request::Release(3), Reply::Refused(Code::HelperNeedsFullDiskAccess)),
        ] {
            assert_eq!(Reply::parse(&reply.encode(), request), Some(reply));
        }
        assert_eq!(Reply::parse(&Reply::Released.encode(), Request::Take), None);
        assert_eq!(Reply::parse(b"{\"ok\":false,\"code\":\"because\"}", Request::Take), None);
        assert_eq!(Reply::parse(b"{\"ok\":true,\"hold\":1,\"path\":\"/x\",\"more\":1}", Request::Take), None);
    }

    #[test]
    fn every_code_has_its_own_name_and_is_found_by_it() {
        let names = [
            "busy",
            "no-such-hold",
            "bad-request",
            "not-allowed",
            "unexpected-path",
            "snapshot-failed",
            "mount-failed",
            "helper-needs-full-disk-access",
        ];
        for name in names {
            assert_eq!(Code::from_name(name).map(Code::name), Some(name));
        }
        assert_eq!(Code::from_name("other"), None);
    }
}
