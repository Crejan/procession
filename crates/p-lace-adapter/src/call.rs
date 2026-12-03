//! The input of a call (SPEC 7.2): what the core writes to standard input, and how an adapter reads it.

use std::fmt;
use std::io::Read;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{MAX_STDIN, SCHEMA_VERSION};

/// The verb, the last argument of the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// What the adapter offers.
    Describe,
    /// The status of a resource.
    Status,
    /// Run an action.
    Act,
    /// Make the target as the register asks.
    Reconcile,
}

impl Verb {
    /// As the argument.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Verb::Describe => "describe",
            Verb::Status => "status",
            Verb::Act => "act",
            Verb::Reconcile => "reconcile",
        }
    }
}

/// A change of the register an adapter can ask to be reconciled after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventName {
    /// A reservation was made (also by adopting a holder).
    Reserved,
    /// A reservation ended, for any reason.
    Released,
    /// The holder changed.
    HandedOver,
}

impl EventName {
    /// As on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            EventName::Reserved => "reserved",
            EventName::Released => "released",
            EventName::HandedOver => "handed-over",
        }
    }
}

/// The resource of a call, with this capability's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resource {
    /// Id.
    pub id: String,
    /// Kind.
    pub kind: String,
    /// Display name.
    pub name: String,
    /// Labels.
    pub labels: std::collections::BTreeMap<String, String>,
    /// Attributes.
    pub attributes: std::collections::BTreeMap<String, Value>,
    /// The settings of the capability this adapter is bound to.
    pub settings: Value,
}

/// A reservation as an adapter sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    /// Identifier.
    pub id: String,
    /// The holder's login.
    pub holder: String,
    /// The holder's name, empty if unknown.
    pub holder_name: String,
    /// The holder's mail address as last asserted, empty if unknown.
    pub holder_mail: String,
    /// What the holder says they do.
    pub purpose: String,
    /// Since.
    pub since: Timestamp,
    /// The end, or `null`.
    pub until: Option<Timestamp>,
    /// The sharees.
    pub shared_with: Vec<Sharee>,
    /// Further accounts the holder uses.
    pub logins: Vec<String>,
}

/// A person a reservation is shared with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sharee {
    /// Login.
    pub login: String,
    /// Mail address as last asserted, empty if unknown.
    pub mail: String,
}

/// Who runs an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    /// Login.
    pub login: String,
    /// Display name, empty if unknown.
    pub name: String,
    /// Mail address, empty if unknown.
    pub mail: String,
    /// The groups of this request.
    pub groups: Vec<String>,
}

/// A call: the verb and its input.
// A call is made once and moved whole: boxing a variant would only cost every reader a deref.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// `describe`.
    Describe {
        /// The other keys of the adapter's configuration table.
        config: Map<String, Value>,
    },
    /// `status`.
    Status {
        /// Settings of the adapter.
        config: Map<String, Value>,
        /// The resource.
        resource: Resource,
        /// Its open reservations.
        reservations: Vec<Reservation>,
        /// What the register held open since the adapter was last in step with it: one entry per reservation and holder,
        /// so one identifier can come twice. `null` where the core holds none.
        applied: Option<Vec<Reservation>>,
    },
    /// `act`.
    Act {
        /// Settings of the adapter.
        config: Map<String, Value>,
        /// The resource.
        resource: Resource,
        /// Its open reservations.
        reservations: Vec<Reservation>,
        /// The action's name.
        action: String,
        /// Its parameters, which the core has checked.
        params: Value,
        /// Who asks.
        caller: Caller,
    },
    /// `reconcile`. It does not say which changes came: the target is to be as `reservations` asks, whatever was before.
    Reconcile {
        /// Settings of the adapter.
        config: Map<String, Value>,
        /// The resource.
        resource: Resource,
        /// Its open reservations now.
        reservations: Vec<Reservation>,
        /// What the register held open since the adapter was last in step with it: one entry per reservation and holder,
        /// so one identifier can come twice. `null` where the core holds none.
        applied: Option<Vec<Reservation>>,
    },
}

#[derive(Serialize, Deserialize)]
struct DescribeIn {
    config: Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct StatusIn {
    config: Map<String, Value>,
    resource: Resource,
    reservations: Vec<Reservation>,
    applied: Option<Vec<Reservation>>,
}

#[derive(Serialize, Deserialize)]
struct ActIn {
    config: Map<String, Value>,
    resource: Resource,
    reservations: Vec<Reservation>,
    action: String,
    params: Value,
    caller: Caller,
}

#[derive(Serialize, Deserialize)]
struct ReconcileIn {
    config: Map<String, Value>,
    resource: Resource,
    reservations: Vec<Reservation>,
    applied: Option<Vec<Reservation>>,
}

/// Why a call could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallError(pub String);

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the call: {}", self.0)
    }
}

impl std::error::Error for CallError {}

impl Call {
    /// The verb.
    #[must_use]
    pub const fn verb(&self) -> Verb {
        match self {
            Call::Describe { .. } => Verb::Describe,
            Call::Status { .. } => Verb::Status,
            Call::Act { .. } => Verb::Act,
            Call::Reconcile { .. } => Verb::Reconcile,
        }
    }

    /// The object the core writes to standard input.
    ///
    /// # Errors
    /// It cannot be written as JSON.
    pub fn to_input(&self) -> Result<Vec<u8>, CallError> {
        let value = match self.clone() {
            Call::Describe { config } => serde_json::to_value(DescribeIn { config }),
            Call::Status { config, resource, reservations, applied } => {
                serde_json::to_value(StatusIn { config, resource, reservations, applied })
            }
            Call::Act { config, resource, reservations, action, params, caller } => {
                serde_json::to_value(ActIn { config, resource, reservations, action, params, caller })
            }
            Call::Reconcile { config, resource, reservations, applied } => {
                serde_json::to_value(ReconcileIn { config, resource, reservations, applied })
            }
        };
        let mut value = value.map_err(|_| CallError("cannot be written".to_owned()))?;
        if let Value::Object(o) = &mut value {
            o.insert("schema_version".to_owned(), SCHEMA_VERSION.into());
        }
        Ok(value.to_string().into_bytes())
    }

    /// The call of `verb` with this input: strict JSON, `schema_version` checked. Members that are not known are
    /// ignored, so that a core may say more.
    ///
    /// # Errors
    /// A verb that is none, or an input that is not that verb's.
    pub fn parse(verb: &str, input: &[u8]) -> Result<Self, CallError> {
        let value = p_ermit::json::parse_slice(input).map_err(|e| CallError(e.to_string()))?;
        if value.get("schema_version").and_then(Value::as_u64) != Some(u64::from(SCHEMA_VERSION)) {
            return Err(CallError("schema_version is not 1".to_owned()));
        }
        fn typed<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T, CallError> {
            serde_json::from_value(v).map_err(|_| CallError("has a member that is wrong or missing".to_owned()))
        }
        Ok(match verb {
            "describe" => Call::Describe { config: typed::<DescribeIn>(value)?.config },
            "status" => {
                let i: StatusIn = typed(value)?;
                Call::Status {
                    config: i.config,
                    resource: i.resource,
                    reservations: i.reservations,
                    applied: i.applied,
                }
            }
            "act" => {
                let i: ActIn = typed(value)?;
                Call::Act {
                    config: i.config,
                    resource: i.resource,
                    reservations: i.reservations,
                    action: i.action,
                    params: i.params,
                    caller: i.caller,
                }
            }
            "reconcile" => {
                let i: ReconcileIn = typed(value)?;
                Call::Reconcile {
                    config: i.config,
                    resource: i.resource,
                    reservations: i.reservations,
                    applied: i.applied,
                }
            }
            _ => return Err(CallError("the last argument is no verb".to_owned())),
        })
    }
}

/// An adapter's side: the verb from the last argument, the object from standard input (at most [`MAX_STDIN`] bytes).
///
/// # Errors
/// As [`Call::parse`], or the input cannot be read or is too large.
pub fn read_call(args: &[String], stdin: impl Read) -> Result<Call, CallError> {
    let verb = args.last().ok_or_else(|| CallError("there is no argument".to_owned()))?;
    let mut input = Vec::new();
    stdin
        .take(MAX_STDIN as u64 + 1)
        .read_to_end(&mut input)
        .map_err(|e| CallError(format!("standard input cannot be read: {}", e.kind())))?;
    if input.len() > MAX_STDIN {
        return Err(CallError("standard input is too large".to_owned()));
    }
    Call::parse(verb, &input)
}
