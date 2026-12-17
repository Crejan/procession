//! A site CA that issues host certificates and revocation lists, for the tests of the programs that carry the list
//! (`tls_crl`): not part of the API, never for a release.

use rcgen::{
    BasicConstraints, CertificateParams, CertificateRevocationListParams, IsCa, Issuer, KeyIdMethod, KeyPair,
    KeyUsagePurpose, RevokedCertParams, SerialNumber, date_time_ymd,
};

/// How long a list lives: [`Life::Current`] ends in the year 2200, [`Life::Past`] ended in 2001.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Current,
    Past,
}

/// A root that may sign certificates and lists.
pub struct SiteCa {
    key: KeyPair,
    params: CertificateParams,
    root_pem: String,
}

impl Default for SiteCa {
    fn default() -> Self {
        SiteCa::new()
    }
}

impl SiteCa {
    #[must_use]
    pub fn new() -> SiteCa {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        SiteCa::named(&format!("test site ca {}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)))
    }

    /// A root of this name: two roots of one name have different keys, and a list of the one is not signed for the other.
    #[must_use]
    pub fn named(name: &str) -> SiteCa {
        let key = KeyPair::generate().expect("a key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        params.distinguished_name.push(rcgen::DnType::CommonName, name);
        let root_pem = params.clone().self_signed(&key).expect("a root").pem();
        SiteCa { key, params, root_pem }
    }

    /// The root as `tls_root` holds it.
    #[must_use]
    pub fn root_pem(&self) -> &str {
        &self.root_pem
    }

    /// A certificate with the serial `serial` for the DNS names `names`: its PEM and its key's PEM.
    #[must_use]
    pub fn issue(&self, names: &[&str], serial: u64) -> (String, String) {
        let key = KeyPair::generate().expect("a key");
        let mut params =
            CertificateParams::new(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>()).expect("params");
        params.serial_number = Some(SerialNumber::from(serial));
        let cert = params.signed_by(&key, &Issuer::new(self.params.clone(), &self.key)).expect("a certificate");
        (cert.pem(), key.serialize_pem())
    }

    /// A list signed by this root, number `number`, that revokes the certificates with the serials `revoked`.
    #[must_use]
    pub fn crl(&self, number: u64, life: Life, revoked: &[u64]) -> String {
        let (this_update, next_update) = match life {
            Life::Current => (date_time_ymd(2020, 1, 1), date_time_ymd(2200, 1, 1)),
            Life::Past => (date_time_ymd(2000, 12, 1), date_time_ymd(2001, 1, 1)),
        };
        let params = CertificateRevocationListParams {
            this_update,
            next_update,
            crl_number: SerialNumber::from(number),
            issuing_distribution_point: None,
            revoked_certs: revoked
                .iter()
                .map(|s| RevokedCertParams {
                    serial_number: SerialNumber::from(*s),
                    revocation_time: date_time_ymd(2020, 6, 1),
                    reason_code: None,
                    invalidity_date: None,
                })
                .collect(),
            key_identifier_method: KeyIdMethod::Sha256,
        };
        params.signed_by(&Issuer::new(self.params.clone(), &self.key)).expect("a list").pem().expect("a PEM")
    }
}
