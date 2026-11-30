//! The library behind `pledge`.
//!
//! - [`agent`]: the SSH agent protocol and the parsers behind it (`SPEC.md`,
//!   section 10, step 1). Nothing there touches a key or a socket.
//! - [`policy`]: whether a local program may use a key (section 3).
//! - [`holder`]: the key holder, the process that holds the keys and parses
//!   nothing. [`agent_conn`], [`control`], [`serve`]: the reader process, which
//!   reads, checks, decides, asks and records (step 2, keys in files).
//! - [`record`], [`dialog`], [`mute`], [`paths`], [`peer`], [`cli`]: the rest
//!   of `pledge serve` and its command line.
//!
//! - [`approvals`], [`service_conn`], [`agents`], [`issue`], [`delegations`],
//!   [`answers`], [`config`], [`seam`]: approvals with keys in
//!   files (step 3): `service.sock`, the checks of `SPEC.md` section 4, the
//!   delegations `pledge agents start` issues, the store of answers.
//!
//! - [`site_bundle`], [`setup_code`], [`enrolment`], [`service_entry`]: the
//!   formats of a person's onboarding and of the broker's list of services
//!   (`doc/approval-formats.md`, sections 10 to 13). The setup that uses them
//!   is not built.
//!
//! Ratings and ceilings are in `p_act::rating`; the shared exchange's codec in
//! `p_act::exchange`. The connection to the broker is not built.

pub mod agent;
pub mod agent_conn;
pub mod agents;
pub mod answers;
pub mod approvals;
pub mod broker_link;
pub mod broker_state;
pub mod certs;
pub mod cli;
pub mod config;
pub mod control;
pub mod delegations;
pub mod dialog;
pub mod enrolment;
pub mod error;
pub mod holder;
pub mod issue;
pub mod mute;
pub mod outside;
pub mod paths;
pub mod peer;
pub mod policy;
pub mod record;
pub mod seam;
pub mod serve;
pub mod service_conn;
pub mod service_entry;
pub mod setup_code;
pub mod shared;
pub mod site_bundle;
pub mod strict;

#[cfg(test)]
mod approvals_tests;
#[cfg(test)]
mod broker_tests;
#[cfg(test)]
mod broker_tls_tests;
#[cfg(test)]
mod holder_double;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod testing;
