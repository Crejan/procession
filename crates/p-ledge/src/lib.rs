//! The library behind `pledge`.
//!
//! - [`agent`]: the SSH agent protocol and the parsers behind it (`SPEC.md`,
//!   section 10, step 1). Nothing there touches a key or a socket.
//! - [`policy`]: whether a local program may use a key (section 3).
//! - [`holder`]: the key holder, the process that holds the keys and parses
//!   nothing. [`agent_conn`], [`control`], [`serve`]: the reader process, which
//!   reads, checks, decides, asks and records (step 2, keys in files).
//! - [`record`], [`dialog`], [`mute`], [`paths`], [`peer`], [`cli`]: the rest
//!   of `pledge serve` and its command line. [`dialog_process`]: the dialogs
//!   shown by a program of their own. [`holders`]: the one key holder, or the
//!   two of a Mac. [`own_keys`]: the keys pledge made, written down.
//!
//! - [`approvals`], [`service_conn`], [`agents`], [`issue`], [`delegations`],
//!   [`answers`], [`config`], [`seam`]: approvals with keys in
//!   files (step 3): `service.sock`, the checks of `SPEC.md` section 4, the
//!   delegations `pledge agents start` issues, the store of answers; `grant`,
//!   the digest that fixes a delegation's grant in its certificate.
//!
//! - [`site_bundle`], [`setup_code`], [`enrolment`]: the formats of a person's
//!   onboarding (`doc/approval-formats.md`, sections 10 to 12), and
//!   [`setup`], which uses them. The service entry (section 13) is `p-act`'s;
//!   [`known_services`] verifies and keeps it. `vpn_key` makes and keeps the
//!   VPN key where the keys are in files; [`vpn_certificate`] reads and checks
//!   the certificate for a person's VPN (section 14), and `vpn_state` keeps
//!   what the checks need and the certificate that was taken.
//!
//! Ratings and ceilings are in `p_act::rating`; the shared exchange's codec in
//! `p_act::exchange`.

pub mod agent;
pub mod agent_conn;
pub mod agents;
pub mod answers;
pub mod approvals;
pub mod backup;
#[cfg(any(target_os = "macos", test))]
mod bound_service;
pub mod broker_link;
pub mod broker_state;
pub mod certs;
pub mod cli;
pub mod code_identity;
#[cfg(target_os = "macos")]
mod code_signature_mac;
pub mod config;
pub mod control;
pub mod control_rules;
pub mod delegations;
mod des;
pub mod dialog;
pub mod dialog_process;
pub mod enrolment;
pub mod error;
pub mod events;
mod grant;
pub mod holder;
#[cfg(any(target_os = "macos", test))]
mod holder_service;
#[cfg(target_os = "macos")]
mod holder_xpc;
pub mod holders;
pub mod issue;
pub mod jobs;
mod kept_file;
pub mod known_services;
pub mod mute;
pub mod narrowing;
pub mod outside;
pub mod own_keys;
pub mod package_form;
pub mod paths;
pub mod peer;
mod pkcs12;
pub mod policy;
pub mod record;
pub mod seam;
pub mod serve;
pub mod service_conn;
pub mod setup;
pub(crate) mod setup_client;
pub mod setup_code;
pub mod shared;
pub mod site_bundle;
pub(crate) mod status;
pub mod strict;
#[cfg(any(target_os = "macos", test))]
mod target_service;
pub(crate) mod terminal;
pub mod ticks;
pub mod version;
pub mod vpn;
pub mod vpn_certificate;
mod vpn_key;
pub mod vpn_profile;
mod vpn_renew;
mod vpn_retire;
mod vpn_state;
mod vpn_take;
mod x509;

#[cfg(test)]
mod approvals_tests;
#[cfg(test)]
mod broker_tests;
#[cfg(test)]
mod broker_tls_tests;
#[cfg(test)]
mod holder_double;
#[cfg(test)]
mod known_services_tests;
#[cfg(test)]
mod mac_form_tests;
#[cfg(test)]
mod narrowing_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod testing;
