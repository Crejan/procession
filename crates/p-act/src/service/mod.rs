//! The service side of the approval system, shared by every service (feature `service`; blocking, no runtime).
//!
//! A service is given by [`Actions`]: its name, its actions and their parameters, and what an approved call does. Everything
//! else is here and is the same for every service: reading and checking a call, rating it, building and signing the request
//! with the service's own key, the exchange with pledge over `service.sock` (later with the broker), verifying the approval
//! (and the clearance), the identifier taken once on disk, the deadline, the classes an agent is told and the mapping of every
//! exact code, the answer writer with the rule for strings from outside, the audit line's format and quoting, and the service
//! key and certificate set-up.

pub mod answer;
pub mod audit;
pub mod certificate;
pub mod clock;
mod core;
pub mod json;
pub mod outcome;
pub mod pledge;
pub mod setup;
pub mod store;
#[cfg(test)]
mod testdir;
#[cfg(test)]
mod tests;
pub mod text_rule;

pub use core::{Actions, Approved, Clock, Event, Found, Handled, Service, Settings, ToolCall};
