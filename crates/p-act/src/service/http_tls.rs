//! TLS for the shared listener (feature `service-http`): the host certificate and its key, read from two files, used for new
//! connections, and read again every 60 seconds.
//!
//! **What is accepted, and by whom.** A pair is accepted **exactly when `rustls` accepts it for a server configuration**: the
//! two files can be read (the key file by the secret-file rules: the running user's, no permission for group or others), the
//! certificate file holds a chain in PEM, the key file holds one private key in PEM that `rustls` can sign with, and the key
//! belongs to the first certificate of the chain (`CertifiedKey::keys_match`). All of it is `rustls`'s own functions and
//! nothing is parsed here. **Nothing here judges dates**: whether a certificate is in its time is the verifier's alone (`pact`
//! refuses one that is not, and the agent is told `unavailable`); a service started with an expired certificate starts and
//! serves.
//!
//! TLS 1.3 only, no client certificate (the caller's identity is the signed call and nothing else), no ALPN.
//!
//! A pair that `rustls` refuses: at the start the start is refused, the message naming the member (`tls_cert` or `tls_key`);
//! at a reload the old pair is kept, the files are read once more [`SETTLE`] later, and what is refused then is logged.
//! A replacement is two writes: a reading between them meets the certificate of one pair with the key of the other, or a
//! file that is being written, and that state is over before anyone could act on a line about it.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use tokio_rustls::TlsAcceptor;

/// How often both files are read again (the broker's rule for its own certificate).
pub const RELOAD_EVERY: Duration = Duration::from_secs(60);

/// How long a refused reading waits for the one that counts: long enough for the second write of a replacement.
pub const SETTLE: Duration = Duration::from_secs(5);

/// A certificate file and a key file are at most this large.
const MAX_FILE_BYTES: u64 = 256 * 1024;

/// The two files of a listener's TLS: absolute paths, both or neither (the settings check that).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsFiles {
    cert: PathBuf,
    key: PathBuf,
}

impl TlsFiles {
    pub(crate) fn new(cert: PathBuf, key: PathBuf) -> TlsFiles {
        TlsFiles { cert, key }
    }

    /// The certificate chain, PEM, leaf first.
    #[must_use]
    pub fn cert(&self) -> &Path {
        &self.cert
    }

    /// The private key, PEM.
    #[must_use]
    pub fn key(&self) -> &Path {
        &self.key
    }
}

/// Why a pair is not accepted: the member and the rule. Never the content of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsError {
    member: &'static str,
    why: String,
}

impl TlsError {
    fn new(member: &'static str, why: impl Into<String>) -> TlsError {
        TlsError { member, why: why.into() }
    }

    /// `tls_cert` or `tls_key`.
    #[must_use]
    pub fn member(&self) -> &'static str {
        self.member
    }
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.member, self.why)
    }
}

impl std::error::Error for TlsError {}

/// Reads and checks the pair, by `rustls`'s own functions.
fn read_pair(files: &TlsFiles) -> Result<Arc<CertifiedKey>, TlsError> {
    let cert_bytes = p_ermit::settings::read_checked(&files.cert, MAX_FILE_BYTES)
        .map_err(|e| TlsError::new("tls_cert", format!("cannot be read: {e}")))?;
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_bytes)
        .collect::<Result<_, _>>()
        .map_err(|_| TlsError::new("tls_cert", "is not a certificate chain in PEM"))?;
    if chain.is_empty() {
        return Err(TlsError::new("tls_cert", "holds no certificate"));
    }
    let key_bytes = p_ermit::settings::read_secret_checked(&files.key, MAX_FILE_BYTES)
        .map_err(|e| TlsError::new("tls_key", format!("cannot be read: {e}")))?;
    let mut keys = PrivateKeyDer::pem_slice_iter(&key_bytes);
    let key = match (keys.next(), keys.next()) {
        (Some(Ok(key)), None) => key,
        (None, _) => return Err(TlsError::new("tls_key", "holds no private key in PEM")),
        (Some(Err(_)), _) | (_, Some(Err(_))) => return Err(TlsError::new("tls_key", "is not a private key in PEM")),
        (Some(Ok(_)), Some(Ok(_))) => return Err(TlsError::new("tls_key", "holds more than one private key")),
    };
    let signing = rustls::crypto::ring::sign::any_supported_type(&key)
        .map_err(|_| TlsError::new("tls_key", "is not a key that can be used to sign"))?;
    let pair = CertifiedKey::new(chain, signing);
    pair.keys_match().map_err(|_| TlsError::new("tls_key", "does not belong to the first certificate of tls_cert"))?;
    Ok(Arc::new(pair))
}

/// The pair in use, replaced as a whole when a new one is accepted.
struct Current(RwLock<Arc<CertifiedKey>>);

impl fmt::Debug for Current {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Current")
    }
}

impl ResolvesServerCert for Current {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.read().ok().map(|pair| Arc::clone(&pair))
    }
}

/// The listener's TLS: the acceptor that new connections are made with, and the files it is read from.
pub struct TlsServer {
    files: TlsFiles,
    current: Arc<Current>,
    acceptor: TlsAcceptor,
}

impl fmt::Debug for TlsServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsServer").field("files", &self.files).finish_non_exhaustive()
    }
}

impl TlsServer {
    /// Reads the pair and makes the acceptor.
    ///
    /// # Errors
    /// The pair is not one `rustls` accepts: [`TlsError`] names the member.
    pub fn load(files: &TlsFiles) -> Result<TlsServer, TlsError> {
        let current = Arc::new(Current(RwLock::new(read_pair(files)?)));
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| TlsError::new("tls_cert", "TLS 1.3 is not available"))?
            .with_no_client_auth()
            .with_cert_resolver(Arc::clone(&current) as Arc<dyn ResolvesServerCert>);
        Ok(TlsServer { files: files.clone(), current, acceptor: TlsAcceptor::from(Arc::new(config)) })
    }

    /// The acceptor for a new connection: it takes the pair in use at the moment of its handshake.
    #[must_use]
    pub fn acceptor(&self) -> TlsAcceptor {
        self.acceptor.clone()
    }

    /// Reads both files again. A new pair `rustls` accepts is used from now on for new connections (`Ok(true)` if it is a
    /// different certificate from the one in use, `Ok(false)` if it is the same); one it refuses leaves the old pair in use.
    ///
    /// # Errors
    /// The new pair is refused: the member and the rule.
    pub fn reload(&self) -> Result<bool, TlsError> {
        let new = read_pair(&self.files)?;
        let mut current =
            self.current.0.write().map_err(|_| TlsError::new("tls_cert", "the pair in use is poisoned"))?;
        let changed = current.cert.first() != new.cert.first();
        *current = new;
        Ok(changed)
    }

    /// Reads both files again on a blocking thread; `None` if that thread did not end.
    async fn reload_off_the_runtime(self: &Arc<Self>) -> Option<Result<bool, TlsError>> {
        let server = Arc::clone(self);
        tokio::task::spawn_blocking(move || server.reload()).await.ok()
    }

    /// Reads the files again every `every`, until the future is dropped; a refused reading is made once more [`SETTLE`]
    /// later. `note` gets a line when a new pair is in use and a line when a pair is still refused then (the same refusal
    /// again is not said again until it changes).
    pub async fn keep_fresh(self: &Arc<Self>, every: Duration, note: impl Fn(&str) + Send + Sync) {
        self.keep_fresh_settling(every, || tokio::time::sleep(SETTLE), note).await;
    }

    /// [`TlsServer::keep_fresh`] with the wait before the second reading given by the caller, so that a test can finish a
    /// replacement inside it.
    pub(crate) async fn keep_fresh_settling<W: Future<Output = ()> + Send>(
        self: &Arc<Self>,
        every: Duration,
        settle: impl Fn() -> W + Send + Sync,
        note: impl Fn(&str) + Send + Sync,
    ) {
        let mut last_refusal: Option<String> = None;
        let mut interval = tokio::time::interval(every);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick is at once, and the files were just read at the start.
        interval.tick().await;
        loop {
            interval.tick().await;
            let mut result = self.reload_off_the_runtime().await;
            if matches!(result, Some(Err(_))) {
                settle().await;
                result = self.reload_off_the_runtime().await;
            }
            match result {
                Some(Ok(true)) => {
                    last_refusal = None;
                    note("tls: the certificate and key on disk are a new pair, now used for new connections");
                }
                Some(Ok(false)) => last_refusal = None,
                Some(Err(e)) => {
                    let line = format!("tls: the pair on disk was refused ({e}); the old pair is kept");
                    if last_refusal.as_deref() != Some(line.as_str()) {
                        note(&line);
                        last_refusal = Some(line);
                    }
                }
                None => {}
            }
        }
    }
}

/// What is left of the header window after a TLS handshake that took `elapsed`: the handshake counts inside the same window,
/// so a client cannot have the header time twice. At least a millisecond, so that a timer is never given zero.
#[must_use]
pub fn window_after_handshake(window: Duration, elapsed: Duration) -> Duration {
    window.saturating_sub(elapsed).max(Duration::from_millis(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handshake_is_part_of_the_header_window() {
        let ten = Duration::from_secs(10);
        assert_eq!(window_after_handshake(ten, Duration::ZERO), ten);
        assert_eq!(window_after_handshake(ten, Duration::from_secs(4)), Duration::from_secs(6));
        assert_eq!(window_after_handshake(ten, ten), Duration::from_millis(1));
        assert_eq!(window_after_handshake(ten, Duration::from_secs(30)), Duration::from_millis(1));
    }
}
