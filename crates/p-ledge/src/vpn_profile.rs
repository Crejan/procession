//! The VPN profile of a person's Mac (`adr/vpn-profiles-on-a-mac.md`, "The profile (P4)" and "The server's
//! certificate"): one `.mobileconfig` per site, an XML property list, unsigned, with one IKEv2 payload per identity of
//! the certificate and the identity (the VPN key and the certificate) as a PKCS#12 payload all of them name.
//!
//! This module makes the file's bytes and runs the three programs of a Mac that the profile needs; what is kept of it
//! and when it is written is [`crate::vpn_state`]'s. What only a Mac shows (that the profile installs, that the
//! gateway accepts what the services send) is the ADR's hand checks M1 to M8, not something this module can test.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_ermit::spawn::StdioOnly as _;
use ring::rand::{SecureRandom as _, SystemRandom};

use crate::error::{Error, Result};
use crate::vpn::{KeyExchange, Vpn};
use crate::vpn_certificate::Identity;

/// The password of the PKCS#12 is this many characters of `[A-Za-z0-9]`.
pub(crate) const PASSWORD_CHARS: usize = 32;
const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
/// `security add-trusted-cert` asks the person; this is how long it may wait for the answer.
const TRUST_WAIT: Duration = Duration::from_secs(300);
const VERIFY_WAIT: Duration = Duration::from_secs(30);
const OPEN_WAIT: Duration = Duration::from_secs(30);
const VERSION_WAIT: Duration = Duration::from_secs(10);
/// The first macOS that takes a post-quantum key exchange in an IKEv2 payload (`PostQuantumKeyExchangeMethods`).
const FIRST_POST_QUANTUM_MACOS: u32 = 26;
/// IANA's IKEv2 transform number of ML-KEM-768 (Transform Type 4).
const ML_KEM_768: i64 = 36;
/// IANA's IKEv2 transform number of Curve25519, the classical group of every profile.
const CURVE25519: i64 = 31;
/// The IPsec policy as `security` names it. It compares the name byte for byte: another spelling is not the policy,
/// and `add-trusted-cert` answers it with its usage text.
const IPSEC_POLICY: &str = "IPSec";

/// What pledge needs of the machine to write a profile and to hand it to the person. The real one is [`System`]; a
/// test puts its own into [`crate::shared::Shared::host`].
pub trait Host: Send + Sync {
    /// Whether profiles are written here: on a Mac only.
    fn writes_profiles(&self) -> bool;
    /// Whether the certificate at `root` is trusted for the IPsec policy already.
    ///
    /// # Errors
    ///
    /// Why the question could not be asked.
    fn ipsec_trusts(&self, root: &Path) -> std::result::Result<bool, String>;
    /// Trusts the certificate at `root` as a root for the IPsec policy, in the person's login keychain and for no
    /// other policy. macOS asks the person to allow it.
    ///
    /// # Errors
    ///
    /// Why it was not done, as the program said.
    fn trust_for_ipsec(&self, root: &Path) -> std::result::Result<(), String>;
    /// Hands the profile to the system, which lists it for the person to install.
    ///
    /// # Errors
    ///
    /// Why it was not done.
    fn open(&self, profile: &Path) -> std::result::Result<(), String>;
    /// The major version of macOS this runs on; `None` where it is no Mac or the version cannot be read.
    fn macos_major(&self) -> Option<u32>;
}

/// The machine pledge runs on.
pub struct System;

impl Host for System {
    fn writes_profiles(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn ipsec_trusts(&self, root: &Path) -> std::result::Result<bool, String> {
        let args = [
            OsStr::new("verify-cert"),
            "-c".as_ref(),
            root.as_os_str(),
            // The certificate asked about is a CA's, which `verify-cert` fails unless this says so.
            "-l".as_ref(),
            "-p".as_ref(),
            IPSEC_POLICY.as_ref(),
            "-q".as_ref(),
        ];
        run("/usr/bin/security", &args, VERIFY_WAIT).map(|out| out.success)
    }

    fn trust_for_ipsec(&self, root: &Path) -> std::result::Result<(), String> {
        let home = std::env::var_os("HOME").filter(|home| Path::new(home).is_absolute()).ok_or("HOME is not set")?;
        let keychain = Path::new(&home).join("Library/Keychains/login.keychain-db");
        let args = [
            OsStr::new("add-trusted-cert"),
            "-r".as_ref(),
            "trustRoot".as_ref(),
            "-p".as_ref(),
            IPSEC_POLICY.as_ref(),
            "-k".as_ref(),
            keychain.as_os_str(),
            root.as_os_str(),
        ];
        let out = run("/usr/bin/security", &args, TRUST_WAIT)?;
        if out.success { Ok(()) } else { Err(out.said) }
    }

    fn open(&self, profile: &Path) -> std::result::Result<(), String> {
        let out = run("/usr/bin/open", &[profile.as_os_str()], OPEN_WAIT)?;
        if out.success { Ok(()) } else { Err(out.said) }
    }

    fn macos_major(&self) -> Option<u32> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let out = run("/usr/bin/sw_vers", &[OsStr::new("-productVersion")], VERSION_WAIT).ok()?;
        out.success.then(|| major_of(&out.printed)).flatten()
    }
}

/// The major version in what `sw_vers -productVersion` prints: `26.0.1` is 26.
fn major_of(printed: &str) -> Option<u32> {
    printed.trim().split('.').next()?.parse().ok()
}

struct Ran {
    success: bool,
    /// What it wrote on standard output, the first line or so.
    printed: String,
    /// What it wrote on standard error, a few lines.
    said: String,
}

/// Runs `program` without a shell, with nothing on its standard input, and waits at most `wait` for it: a program
/// that is still there then is killed.
fn run(program: &str, args: &[&OsStr], wait: Duration) -> std::result::Result<Ran, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdio_only()
        .spawn()
        .map_err(|e| format!("{program} did not start: {e}"))?;
    let end = Instant::now() + wait;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                drop(child.kill());
                drop(child.wait());
                return Err(format!("{program} did not finish in {} seconds", wait.as_secs()));
            }
            Err(e) => return Err(format!("{program} cannot be waited for: {e}")),
        }
    };
    let mut printed = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        drop(std::io::Read::read_to_end(&mut std::io::Read::take(stdout, 200), &mut printed));
    }
    let printed = String::from_utf8_lossy(&printed).trim().to_owned();
    let mut said = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        drop(std::io::Read::read_to_end(&mut std::io::Read::take(stderr, 2000), &mut said));
    }
    let said = String::from_utf8_lossy(&said).trim().to_owned();
    Ok(Ran {
        success: status.success(),
        printed,
        said: if said.is_empty() { format!("{program} {status}") } else { said },
    })
}

/// A random password for the PKCS#12: [`PASSWORD_CHARS`] characters of `[A-Za-z0-9]`, from the system's random source.
///
/// # Errors
///
/// [`Error::Refused`] if the source gives none.
pub(crate) fn password(rng: &SystemRandom) -> Result<String> {
    let mut text = String::with_capacity(PASSWORD_CHARS);
    let mut bytes = [0_u8; 64];
    while text.len() < PASSWORD_CHARS {
        rng.fill(&mut bytes).map_err(|_| Error::Refused("the system's random source gave no password".into()))?;
        // 248 is the largest multiple of 62 below 256: a byte above it is not used, so no character is likelier.
        for byte in bytes.iter().filter(|byte| **byte < 248) {
            if text.len() < PASSWORD_CHARS {
                text.push(char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]));
            }
        }
    }
    Ok(text)
}

/// A version 4 UUID, upper case, as profiles write them.
fn uuid(rng: &SystemRandom) -> Result<String> {
    let mut bytes = [0_u8; 16];
    rng.fill(&mut bytes).map_err(|_| Error::Refused("the system's random source gave no UUID".into()))?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// The members of a property list that pledge writes.
enum Plist {
    Text(String),
    Integer(i64),
    Flag(bool),
    Data(Vec<u8>),
    Dict(Vec<(&'static str, Plist)>),
    Array(Vec<Plist>),
}

fn text(value: impl Into<String>) -> Plist {
    Plist::Text(value.into())
}

fn escape(value: &str, out: &mut String) -> Result<()> {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {
                return Err(Error::Refused("a name in the profile holds a control character".into()));
            }
            c => out.push(c),
        }
    }
    Ok(())
}

impl Plist {
    fn write(&self, depth: usize, out: &mut String) -> Result<()> {
        let tabs = "\t".repeat(depth);
        match self {
            Self::Text(value) => {
                out.push_str(&format!("{tabs}<string>"));
                escape(value, out)?;
                out.push_str("</string>\n");
            }
            Self::Integer(value) => out.push_str(&format!("{tabs}<integer>{value}</integer>\n")),
            Self::Flag(value) => out.push_str(&format!("{tabs}<{value}/>\n")),
            Self::Data(bytes) => {
                out.push_str(&format!("{tabs}<data>\n"));
                let encoded = STANDARD.encode(bytes);
                for line in encoded.as_bytes().chunks(64) {
                    out.push_str(&format!("{tabs}{}\n", String::from_utf8_lossy(line)));
                }
                out.push_str(&format!("{tabs}</data>\n"));
            }
            Self::Dict(members) => {
                out.push_str(&format!("{tabs}<dict>\n"));
                for (key, member) in members {
                    out.push_str(&format!("{tabs}\t<key>{key}</key>\n"));
                    member.write(depth + 1, out)?;
                }
                out.push_str(&format!("{tabs}</dict>\n"));
            }
            Self::Array(items) => {
                out.push_str(&format!("{tabs}<array>\n"));
                for item in items {
                    item.write(depth + 1, out)?;
                }
                out.push_str(&format!("{tabs}</array>\n"));
            }
        }
        Ok(())
    }
}

/// The key exchange a profile asks for (`adr/vpn-key-exchange-hybrid-post-quantum.md`, "The profile on a Mac").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exchange {
    /// X25519, because the site's responder takes no hybrid.
    Classical,
    /// X25519 and ML-KEM-768, with no fallback to the classical exchange.
    Hybrid,
    /// X25519 although the site's responder takes the hybrid: this Mac is before macOS 26, or its version cannot be
    /// read (`None`). A hybrid profile on such a Mac would name keys it does not take.
    MacWithout(Option<u32>),
}

impl Exchange {
    /// What a profile for a site that says `site` asks of a Mac whose macOS is `macos`.
    pub(crate) fn of(site: KeyExchange, macos: Option<u32>) -> Self {
        match (site, macos) {
            (KeyExchange::Classical, _) => Self::Classical,
            (KeyExchange::Hybrid, Some(major)) if major >= FIRST_POST_QUANTUM_MACOS => Self::Hybrid,
            (KeyExchange::Hybrid, other) => Self::MacWithout(other),
        }
    }

    /// The line the person is told where the profile is classical although the site takes the hybrid.
    pub(crate) fn note(self) -> Option<String> {
        let Self::MacWithout(macos) = self else { return None };
        let this = macos.map_or_else(
            || "pledge could not read this Mac's macOS version".to_owned(),
            |major| format!("this Mac runs macOS {major}"),
        );
        Some(format!(
            "The site's VPN takes the hybrid post-quantum key exchange, which needs macOS {FIRST_POST_QUANTUM_MACOS} or \
             later; {this}, so the profile asks for the classical exchange only. If the site requires the hybrid, the \
             VPN does not connect until macOS is updated and `pledge vpn profile` or the next certificate writes a new \
             profile."
        ))
    }
}

/// What a profile is made from.
pub(crate) struct Input<'a> {
    pub(crate) site: &'a str,
    pub(crate) person: &'a str,
    pub(crate) vpn: &'a Vpn,
    /// The certificate's identities, in its order: one VPN payload each.
    pub(crate) identities: &'a [Identity],
    /// The PKCS#12 of the VPN key and the certificate.
    pub(crate) pkcs12: &'a [u8],
    /// Its password, written in the file.
    pub(crate) password: &'a str,
    /// The key exchange the profile asks for.
    pub(crate) exchange: Exchange,
}

/// The security association's parameters: AES-256-GCM, SHA2-256 for the PRF, X25519, a day. The IKE SA's also name
/// ML-KEM-768 where the profile is hybrid; the child SAs' never do, because the IKE SA's hybrid covers their keys.
fn parameters(post_quantum: bool) -> Plist {
    let mut members = vec![
        ("DiffieHellmanGroup", Plist::Integer(CURVE25519)),
        ("EncryptionAlgorithm", text("AES-256-GCM")),
        ("IntegrityAlgorithm", text("SHA2-256")),
        ("LifeTimeInMinutes", Plist::Integer(1440)),
    ];
    if post_quantum {
        members.push(("PostQuantumKeyExchangeMethods", Plist::Array(vec![Plist::Integer(ML_KEM_768)])));
    }
    Plist::Dict(members)
}

/// The profile's identifier, which is the site's: a new write replaces the profile of this site and no other.
#[must_use]
pub(crate) fn identifier(site: &str) -> String {
    format!("pledge.vpn.{site}")
}

/// The file `<person>-<site>.p12` that the identity payload names.
#[must_use]
pub(crate) fn p12_name(person: &str, site: &str) -> String {
    format!("{person}-{site}.p12")
}

/// The members of one payload's `IKEv2` dictionary, in the order of the keys' names.
fn ikev2(identity: &Identity, identity_uuid: &str, vpn: &Vpn, hybrid: bool) -> Vec<(&'static str, Plist)> {
    let mut members = vec![
        ("AuthenticationMethod", text("Certificate")),
        ("CertificateType", text("ECDSA256")),
        ("ChildSecurityAssociationParameters", parameters(false)),
        ("ExtendedAuthEnabled", Plist::Integer(0)),
        ("IKESecurityAssociationParameters", parameters(hybrid)),
        ("LocalIdentifier", text(identity.name.clone())),
        ("PayloadCertificateUUID", text(identity_uuid)),
        ("RemoteAddress", text(vpn.server.clone())),
        ("RemoteIdentifier", text(vpn.remote_id.clone())),
    ];
    if hybrid {
        // The VPN does not connect where the responder refuses the hybrid: a forged refusal cannot take the Mac down to
        // the classical exchange. The key sorts before `AuthenticationMethod`.
        members.insert(0, ("AllowPostQuantumKeyExchangeFallback", Plist::Integer(0)));
    }
    members
}

/// The `.mobileconfig` for `input`, with new UUIDs.
///
/// # Errors
///
/// [`Error::Refused`] if the random source gives no UUID or a name holds a control character.
pub(crate) fn mobileconfig(input: &Input<'_>) -> Result<Vec<u8>> {
    let rng = SystemRandom::new();
    let Input { site, person, vpn, identities, pkcs12, password, exchange } = input;
    let hybrid = *exchange == Exchange::Hybrid;
    let base = identifier(site);
    let identity_uuid = uuid(&rng)?;
    let mut content = vec![Plist::Dict(vec![
        ("Password", text(*password)),
        ("PayloadCertificateFileName", text(p12_name(person, site))),
        ("PayloadContent", Plist::Data((*pkcs12).to_vec())),
        ("PayloadDisplayName", text(format!("{site} VPN identity"))),
        ("PayloadIdentifier", text(format!("{base}.identity"))),
        ("PayloadType", text("com.apple.security.pkcs12")),
        ("PayloadUUID", text(identity_uuid.clone())),
        ("PayloadVersion", Plist::Integer(1)),
    ])];
    for identity in *identities {
        let name = format!("{site} {}", identity.segment);
        content.push(Plist::Dict(vec![
            ("IKEv2", Plist::Dict(ikev2(identity, &identity_uuid, vpn, hybrid))),
            ("PayloadDisplayName", text(name.clone())),
            ("PayloadIdentifier", text(format!("{base}.segment.{}", identity.segment))),
            ("PayloadType", text("com.apple.vpn.managed")),
            ("PayloadUUID", text(uuid(&rng)?)),
            ("PayloadVersion", Plist::Integer(1)),
            ("UserDefinedName", text(name)),
            ("VPNType", text("IKEv2")),
        ]));
    }
    let profile = Plist::Dict(vec![
        ("PayloadContent", Plist::Array(content)),
        ("PayloadDescription", text(format!("Written by pledge for {person} at {site}."))),
        ("PayloadDisplayName", text(format!("{site} VPN"))),
        ("PayloadIdentifier", text(base)),
        ("PayloadRemovalDisallowed", Plist::Flag(false)),
        ("PayloadScope", text("User")),
        ("PayloadType", text("Configuration")),
        ("PayloadUUID", text(uuid(&rng)?)),
        ("PayloadVersion", Plist::Integer(1)),
    ]);
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n",
    );
    profile.write(0, &mut out)?;
    out.push_str("</plist>\n");
    Ok(out.into_bytes())
}

/// What the person is told after the profile is written, one line each. `trust` is why the server is not trusted for
/// the VPN yet, if it is not; `opened` is why `open` did not list the profile, if it did not; `exchange` is what the
/// profile just written asks for, where it was just written.
#[must_use]
pub(crate) fn words(
    site: &str,
    file: &Path,
    trust: Option<&str>,
    opened: Option<&str>,
    exchange: Option<Exchange>,
) -> Vec<String> {
    let mut told = Vec::new();
    match opened {
        None => told.push(format!("The profile `{site} VPN` waits in System Settings.")),
        Some(why) => {
            told.push(format!("The profile `{site} VPN` is written, but pledge could not open it ({why})."));
            told.push(format!("Double-click {} in Finder.", file.display()));
        }
    }
    told.push(
        "Install it there: Privacy & Security, Profiles (macOS 13 and 14), or General, Device Management (macOS 15 and \
         later)."
            .into(),
    );
    told.push("It shows as not verified: that is expected, pledge wrote it and does not sign it.".into());
    told.push(format!("It replaces the earlier `{site} VPN` profile, with the VPN services it made."));
    if let Some(note) = exchange.and_then(Exchange::note) {
        told.push(note);
    }
    if let Some(why) = trust {
        told.push(format!(
            "The VPN server is not trusted yet ({why}). The VPN does not connect until macOS trusts the site's root \
             for the VPN: `pledge vpn profile` asks again."
        ));
    }
    told
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    #[test]
    fn the_password_has_32_characters_of_the_alphabet_and_is_new_each_time() {
        let rng = SystemRandom::new();
        let (first, second) = (password(&rng).expect("password"), password(&rng).expect("password"));
        for one in [&first, &second] {
            assert_eq!(one.len(), PASSWORD_CHARS);
            assert!(one.bytes().all(|b| ALPHABET.contains(&b)), "{one}");
        }
        assert_ne!(first, second);
    }

    #[test]
    fn a_uuid_is_version_4_in_the_form_of_a_profile() {
        let rng = SystemRandom::new();
        let one = uuid(&rng).expect("uuid");
        let parts: Vec<&str> = one.split('-').collect();
        assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [8, 4, 4, 4, 12], "{one}");
        assert!(parts[2].starts_with('4') && "89AB".contains(&parts[3][..1]), "{one}");
        assert_ne!(one, uuid(&rng).expect("uuid"));
    }

    #[test]
    fn a_name_with_markup_or_a_control_character_cannot_break_the_file() {
        let mut out = String::new();
        escape("a<b>&\"'", &mut out).expect("escaped");
        assert_eq!(out, "a&lt;b&gt;&amp;&quot;&apos;");
        assert!(escape("a\u{1}b", &mut out).is_err());
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = crate::testing::TestDir::new("fd-vpn");
        let report = dir.path().join("report");
        let leak = Leak::new();
        let script = leak.script(&report);
        let ran = run("/bin/sh", &[OsStr::new("-c"), script.as_ref()], crate::testing::guard::HANG_GUARD).expect("ran");
        assert!(ran.success, "{}", ran.said);
        assert_free(&report, "security and open");
    }
}
