//! The vocabulary the approval system's programs share, and nothing else.
//!
//! `doc/approval-formats.md` is the specification; `doc/approvals.md` section 1
//! defines the terms. **With its default features** this crate has no policy, no sockets and no I/O beyond running
//! `ssh-keygen` (`keygen`); the features add what the programs share beyond the vocabulary: `pact` (the agent's signer,
//! with its HTTP client and its socket), `service` (the core every service shares: pledge's `service.sock`, the used
//! identifiers on disk, the audit line and the service's key set-up; blocking, no runtime) and the TLS and TOML options.
//!
//! - [`rating`]: how bad an action can be, and the ceilings that follow.
//! - [`Call`], [`Request`], [`Clearance`]: documents that are parsed from bytes
//!   and keep those bytes. Nothing is ever re-serialised: what is signed and
//!   verified is the bytes a document was parsed from, or the bytes it was
//!   written to once.
//! - [`sign`]: signing and verifying with `ssh-keygen -Y`, one function per
//!   document type and direction, and reading the person out of a signature.
//! - [`DocumentHash`]: `sha256:<hex>` of a document's bytes.
//! - [`service`] (feature `service`): the core every service shares, given what is the service's own by the trait
//!   `service::Actions`.
//! - [`pattern`] (feature `pattern`, part of `service`): a pattern that holds a parameter only as a whole.
//! - [`peer`] and [`settings`]: who is on the other end of a Unix socket, and the checks on a settings file; the crate
//!   `p-ermit`, re-exported (they need nothing of the feature `formats`).

#[cfg(feature = "formats")]
mod error;
#[cfg(feature = "formats")]
mod hash;
#[cfg(feature = "https-client")]
pub mod https;
#[cfg(feature = "formats")]
mod object;
#[cfg(feature = "formats")]
mod request;
#[cfg(feature = "formats")]
mod service_entry;
#[cfg(feature = "formats")]
mod text;
#[cfg(feature = "formats")]
mod time;
pub mod url_rule;

#[cfg(any(feature = "service", feature = "broker-tls"))]
mod anchors;
#[cfg(feature = "formats")]
pub mod broker;
#[cfg(feature = "broker-tls")]
pub mod broker_tls;
#[cfg(feature = "formats")]
pub mod call;
#[cfg(feature = "formats")]
pub mod clearance;
#[cfg(feature = "formats")]
pub mod exchange;
#[cfg(feature = "formats")]
pub mod limits;
#[cfg(feature = "pact")]
pub mod pact;
// In the tests of any feature set: the landing check tests this crate with its default features.
#[cfg(any(feature = "pattern", test))]
pub mod pattern;
/// The service side: the core every service shares (feature `service`; blocking).
#[cfg(feature = "service")]
pub mod service;
/// Who is on the other end of a Unix socket: `p_ermit::peer`, re-exported.
#[cfg(unix)]
pub use p_ermit::peer;
/// A site CA that issues certificates and revocation lists, for tests: not part of the API.
#[cfg(any(all(test, feature = "tls-crl"), all(feature = "broker-test-support", feature = "tls-crl")))]
#[doc(hidden)]
pub mod crl_testkit;
#[cfg(unix)]
pub mod keygen;
#[cfg(feature = "formats")]
pub mod rating;
#[cfg(unix)]
pub mod settings;
#[cfg(feature = "formats")]
pub mod sign;
#[cfg(feature = "formats")]
pub mod sshsig;
/// The hang guard of the tests (and of the scripted broker): not part of the API.
#[cfg(any(test, feature = "broker-test-support"))]
#[doc(hidden)]
pub mod testing;
#[cfg(feature = "tls-crl")]
pub mod tls_crl;

#[cfg(feature = "formats")]
pub use call::{Call, CallContent, CallId, NotShowable, ServiceId};
#[cfg(feature = "formats")]
pub use clearance::Clearance;
#[cfg(feature = "formats")]
pub use error::ParseError;
#[cfg(feature = "formats")]
pub use hash::{Document, DocumentHash};
#[cfg(feature = "formats")]
pub use request::Request;
#[cfg(feature = "formats")]
pub use service_entry::{EntryFault, HostTrust, Narrowable, ServiceEntry, is_service_url};
/// A host's name (formats section 3); a person's name is `p_ermit::text::is_login`.
#[cfg(feature = "formats")]
pub use text::is_host_name;
#[cfg(feature = "formats")]
pub use time::Timestamp;
