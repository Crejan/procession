//! A seam for the tests of `pact`'s https client, **in tests only**: the real `ureq` agent with its real TLS layer
//! (`rustls`, our root, our provider, the name taken from the URL), but the bytes go over a Unix socket instead of TCP, and
//! the resolver does not look at the name. The sandbox cannot bind a TCP port, so without this the URL's name, the chain and
//! the dates of a certificate could only be tested where one can.
//!
//! It uses `ureq`'s `unversioned` API (`Agent::with_parts`, `Connector`, `Transport`), which `ureq` does not promise to keep.
//! That is why `ureq` is pinned to an exact version in `Cargo.toml`: **an upgrade must be checked against these tests, and
//! this module may have to change with it** (the test that a TLS 1.2 server is refused is the guard for the TLS 1.3 rule).

use std::cell::RefCell;
use std::fmt;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use crate::testing::HANG_GUARD;
use ureq::Error;
use ureq::unversioned::resolver::{ArrayVec, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, LazyBuffers, NextTimeout, RustlsConnector, Transport,
};

/// What `ureq` told the transport about one read: whether the exchange has a limit as a whole, and the limit of that
/// read alone.
pub(crate) type ReadLimits = (bool, Option<Duration>);

thread_local! {
    /// The reads this thread's agents made: `ureq` is blocking and reads on the caller's thread.
    static READS: RefCell<Vec<ReadLimits>> = const { RefCell::new(Vec::new()) };
}

/// The reads of this thread since the last call.
pub(crate) fn reads() -> Vec<ReadLimits> {
    READS.take()
}

/// How to reach "the service": a connection to the socket the fake server listens on.
#[derive(Clone)]
pub(crate) struct Dial(pub Arc<dyn Fn() -> std::io::Result<UnixStream> + Send + Sync>);

impl fmt::Debug for Dial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Dial")
    }
}

/// The agent's connector: dials the socket, then ureq's own TLS layer on top.
pub(crate) fn connector(dial: &Dial) -> impl Connector + use<> {
    UnixConnector(dial.clone()).chain(RustlsConnector::default())
}

/// The same, with our own TLS layer that checks a revocation list (`https::CrlTlsConnector`) in place of `ureq`'s.
pub(crate) fn connector_with_crl(dial: &Dial, tls: crate::https::CrlTlsConnector) -> impl Connector + use<> {
    UnixConnector(dial.clone()).chain(tls)
}

pub(crate) fn resolver() -> impl Resolver {
    AnyName
}

struct UnixConnector(Dial);

impl fmt::Debug for UnixConnector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UnixConnector")
    }
}

impl Connector for UnixConnector {
    type Out = UnixTransport;

    fn connect(&self, details: &ConnectionDetails, _chained: Option<()>) -> Result<Option<UnixTransport>, Error> {
        let stream = (self.0.0)()?;
        let config = details.config;
        let buffers = LazyBuffers::new(config.input_buffer_size(), config.output_buffer_size());
        Ok(Some(UnixTransport { stream, buffers }))
    }
}

struct UnixTransport {
    stream: UnixStream,
    buffers: LazyBuffers,
}

impl fmt::Debug for UnixTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("UnixTransport")
    }
}

/// Setting a timeout on a socket whose peer has already closed fails with `EINVAL` on macOS, although what the peer sent is still
/// there to read (the fake server answers and drops the connection; under load the client is still configuring the stream).
/// `ureq`'s own TCP transport ignores exactly this error on exactly this system (`update_timeout` in its `tcp.rs`), and so does
/// this one: the read or write that follows shows a real failure. Any other error is returned.
fn set_timeout(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(e) if cfg!(target_os = "macos") && e.kind() == std::io::ErrorKind::InvalidInput => Ok(()),
        other => other,
    }
}

fn limit(timeout: NextTimeout) -> Option<Duration> {
    // Whatever is left of what `ureq` grants, and under the tests' hang guard where it grants everything.
    Some(timeout.not_zero().map_or(HANG_GUARD, |t| (*t).min(HANG_GUARD)))
}

impl Transport for UnixTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        let timeout = timeout.for_write();
        set_timeout(self.stream.set_write_timeout(limit(timeout)))?;
        let output = &self.buffers.output()[..amount];
        match self.stream.write_all(output) {
            Ok(()) => Ok(()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                Err(Error::Timeout(timeout.reason))
            }
            Err(e) => Err(e.into()),
        }
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        READS.with_borrow_mut(|r| r.push((!timeout.after.is_not_happening(), timeout.per_read.map(|d| *d))));
        let timeout = timeout.for_read();
        set_timeout(self.stream.set_read_timeout(limit(timeout)))?;
        let input = self.buffers.input_append_buf();
        let amount = loop {
            match self.stream.read(input) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Err(Error::Timeout(timeout.reason));
                }
                Err(e) => return Err(e.into()),
            }
        };
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        true
    }
}

/// Resolves any name to one address that is never dialled: the connector ignores it.
struct AnyName;

impl fmt::Debug for AnyName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AnyName")
    }
}

impl Resolver for AnyName {
    fn resolve(
        &self,
        _uri: &ureq::http::Uri,
        _config: &ureq::config::Config,
        _timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let mut found = ArrayVec::from_fn(|_| "0.0.0.0:1".parse().expect("an address"));
        found.push("10.0.0.1:443".parse().expect("an address"));
        Ok(found)
    }
}
