//! The client end of a TLS connection to the site's broker, blocking, with no runtime: what a service (and, one day, pledge)
//! needs to speak the exchange's lines over TLS 1.3 (`approval-connections.md` section 4, "Connection").
//!
//! - [`client_config`]: TLS 1.3 only, the `ring` provider, **the site's TLS root and nothing else** as the anchor (no
//!   operating-system roots), no client certificate. The approvals CA's key, which says who signed what, is another anchor for
//!   another purpose and never appears here.
//! - [`Wire`]: what a connection is made of: a TCP stream, a Unix stream (tests), with the two timeouts.
//! - [`TlsLines`]: the handshake, then lines out and lines in, a read that waits at most a stated time.
//!
//! The framing is [`crate::exchange::LineBuffer`]'s: one rule for a line at most [`crate::exchange::MAX_LINE`] bytes,
//! whoever reads it.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::broker::{TLS_EXPORTER_CONTEXT, TLS_EXPORTER_LABEL, TLS_EXPORTER_LENGTH};
use crate::exchange::LineBuffer;

pub use crate::anchors::{AnchorError, anchors_distinct};

/// A byte stream with the two timeouts a connection to the broker needs.
pub trait Wire: Read + Write + Send {
    /// How long a read may wait (`None`: for ever).
    ///
    /// # Errors
    /// What the system says; on a peer that is already gone some systems refuse (the next read shows it).
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    /// How long a write may wait.
    ///
    /// # Errors
    /// What the system says.
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl Wire for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

impl Wire for UnixStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        UnixStream::set_read_timeout(self, timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        UnixStream::set_write_timeout(self, timeout)
    }
}

impl Wire for Box<dyn Wire> {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_write_timeout(timeout)
    }
}

/// As [`client_config`], with the site CA's revocation list `crl_der` (`p_act::tls_crl`, already checked under the root by the
/// caller): the server's certificate is looked up on it, the end entity only, and a certificate without a list for its issuer
/// is allowed. A list past its `nextUpdate` is still used (`rustls` ignores the date unless told to enforce it): nothing here
/// stops a connection because the list is old. A server certificate on the list is a refused handshake.
///
/// # Errors
/// A sentence if the root does not read or `rustls` does not take the list.
pub fn client_config_with_crl(root_pem: &str, crl_der: &[u8]) -> Result<Arc<ClientConfig>, String> {
    use rustls::client::WebPkiServerVerifier;
    use rustls::pki_types::CertificateRevocationListDer;
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(root_pem.as_bytes()) {
        roots.add(cert.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    if roots.is_empty() {
        return Err("the root holds no certificate".into());
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
        .with_crls([CertificateRevocationListDer::from(crl_der.to_vec())])
        .only_check_end_entity_revocation()
        .allow_unknown_revocation_status()
        .build()
        .map_err(|e| e.to_string())?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// The TLS client configuration: TLS 1.3 only, the `ring` provider, the certificates in `root_pem` as the only roots, no
/// client certificate.
///
/// # Errors
/// A sentence if `root_pem` holds no certificate or one that does not read.
pub fn client_config(root_pem: &str) -> Result<Arc<ClientConfig>, String> {
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(root_pem.as_bytes()) {
        roots.add(cert.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    if roots.is_empty() {
        return Err("the root holds no certificate".into());
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// What [`TlsLines::read_line`] fails with when a line breaks the framing's bound (carried inside the `io::Error`, so that it
/// is told from a TLS error, which is `InvalidData` too).
#[derive(Debug)]
pub struct LineTooLong(pub crate::exchange::ExchangeError);

impl std::fmt::Display for LineTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for LineTooLong {}

/// A TLS 1.3 connection that reads and writes lines.
pub struct TlsLines<W: Wire> {
    stream: StreamOwned<ClientConnection, W>,
    lines: LineBuffer,
}

impl<W: Wire> TlsLines<W> {
    /// Runs the handshake on `wire` within `handshake` for each step, checking the server's certificate for `name`.
    ///
    /// # Errors
    /// `name` is not a name a certificate can have; the handshake fails (an untrusted or wrong certificate, a peer that
    /// speaks no TLS 1.3) or takes too long.
    pub fn connect(config: Arc<ClientConfig>, name: &str, mut wire: W, handshake: Duration) -> io::Result<Self> {
        let name = ServerName::try_from(name.to_owned())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "not a server name"))?;
        wire.set_read_timeout(Some(handshake))?;
        wire.set_write_timeout(Some(handshake))?;
        let mut conn = ClientConnection::new(config, name).map_err(io::Error::other)?;
        while conn.is_handshaking() {
            conn.complete_io(&mut wire)?;
        }
        Ok(Self { stream: StreamOwned::new(conn, wire), lines: LineBuffer::new() })
    }

    /// The 32 bytes this connection exports (RFC 5705; the label, the empty context and the length that
    /// [`crate::broker`] names, which the broker's side derives the same way): what the sign-in's `tls` member carries, so
    /// that a signature made for one connection is of no use on another.
    ///
    /// # Errors
    /// The handshake is not complete, or the connection cannot export.
    pub fn export_binding(&self) -> io::Result<[u8; TLS_EXPORTER_LENGTH]> {
        let mut out = [0_u8; TLS_EXPORTER_LENGTH];
        self.stream
            .conn
            .export_keying_material(&mut out, TLS_EXPORTER_LABEL, TLS_EXPORTER_CONTEXT)
            .map_err(io::Error::other)?;
        Ok(out)
    }

    /// Writes `line` (which carries its `\n`) whole, waiting at most `within`.
    ///
    /// # Errors
    /// The connection is broken or the peer does not read.
    pub fn write_line(&mut self, line: &[u8], within: Duration) -> io::Result<()> {
        self.stream.sock.set_write_timeout(Some(within))?;
        self.stream.write_all(line)?;
        self.stream.flush()
    }

    /// The next line without its `\n`, waiting at most about `wait` for it: `Ok(None)` if there is none yet (what has
    /// arrived of a line stays for the next call). What arrived is given also after a write of ours has failed.
    ///
    /// # Errors
    /// The peer closed (`UnexpectedEof`), the connection broke, or a line is longer than the bound.
    pub fn read_line(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>> {
        loop {
            match self.lines.next_line() {
                Ok(Some(line)) => return Ok(Some(line)),
                Ok(None) => {}
                Err(e) => return Err(io::Error::new(io::ErrorKind::InvalidData, LineTooLong(e))),
            }
            // If the timeout cannot be set because the peer has gone, the read below shows it.
            let _ = self.stream.sock.set_read_timeout(Some(wait.max(Duration::from_millis(1))));
            let mut chunk = [0_u8; 8192];
            match self.read_plain(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.lines.push(&chunk[..n]),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// As the stream's own read, except that no failed write hides what arrived: `StreamOwned` first writes what is still
    /// queued and reads nothing if that fails, so what the peer sent before it closed would be lost behind our write.
    fn read_plain(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let StreamOwned { conn, sock } = &mut self.stream;
        loop {
            match conn.reader().read(buf) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                read => return read,
            }
            // What is queued (rustls's own, or what a failed write left): tried, never required.
            if conn.wants_write() {
                let _ = conn.write_tls(sock);
            }
            conn.read_tls(sock)?;
            if let Err(e) = conn.process_new_packets() {
                let _ = conn.write_tls(sock); // the alert
                return Err(io::Error::new(io::ErrorKind::InvalidData, e));
            }
        }
    }
}
