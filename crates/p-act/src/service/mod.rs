//! The service side of the approval system, shared by every service (feature `service`; blocking, no runtime).
//!
//! A service is given by [`Actions`]: its name, its actions and their parameters, and what an approved call does. Everything
//! else is here and is the same for every service: reading and checking a call, rating it, building and signing the request
//! with the service's own key, the exchange with pledge over `service.sock` (later with the broker), verifying the approval
//! (and the clearance), the identifier taken once on disk, the deadline, the classes an agent is told and the mapping of every
//! exact code, the answer writer with the rule for strings from outside, the audit line's format and quoting, and the service
//! key and certificate set-up.

// The API: `Actions` and the rest of `core`, `outcome` (what an agent is told), `audit`, `setup`, `answer` and `text_rule` (what a
// verb's answer goes through). The modules marked `doc(hidden)` are the service's insides, public only because the types of
// `Service` and the facades of p-robe name them; they are not documented API and may change with the move.
pub mod answer;
pub mod audit;
#[cfg(feature = "service-broker")]
pub mod broker_link;
#[cfg(any(feature = "broker-test-support", all(test, feature = "service-broker")))]
#[doc(hidden)]
pub mod broker_testkit;
pub mod catalogue;
#[doc(hidden)]
pub mod certificate;
#[doc(hidden)]
pub mod clock;
mod core;
#[cfg(feature = "service-broker")]
pub mod entry;
#[cfg(feature = "service-http")]
pub mod http;
#[cfg(feature = "service-http")]
pub mod http_tls;
#[cfg(feature = "service-http")]
pub mod mcp;
pub mod outcome;
#[doc(hidden)]
pub mod pledge;
#[doc(hidden)]
pub mod record;
pub mod settings;
pub mod setup;
#[doc(hidden)]
pub mod store;
#[cfg(test)]
mod tests;
pub mod text_rule;

#[cfg(feature = "service-broker")]
pub use broker_link::{BrokerLink, Timing};
pub use catalogue::{ParamSpec, ToolSpec};
pub use core::{Actions, Approved, Caller, Clock, Event, Found, Handled, Rejected, Service, ToolCall, Trust};
#[cfg(feature = "service-broker")]
pub use entry::{ENTRY_MEMBERS, Entrant, EntrySender, EntrySettings, EntryState};
pub use settings::{
    Approver, BROKER_MEMBERS, Broker, BrokerBlock, BrokerParts, CommonParts, Local, LocalParts, Settings,
    SettingsError, certificate_path,
};
