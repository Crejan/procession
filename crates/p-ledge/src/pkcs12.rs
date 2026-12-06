//! The PKCS#12 of a VPN profile (RFC 7292; `adr/vpn-profiles-on-a-mac.md`, "The PKCS#12"): the VPN key and the person's
//! certificate as one identity, and the intermediate beside them so that the client can send the chain.
//!
//! The form every macOS imports: both bags encrypted with `pbeWithSHAAnd3-KeyTripleDES-CBC`, a SHA-1 MAC, 2048
//! iterations. Its weakness costs nothing, since the profile that holds this holds the password too. The newer form
//! (PBES2 with AES-256) is known not to be read by some macOS versions.

use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use ring::hmac::{HMAC_SHA1_FOR_LEGACY_USE_ONLY, Key, sign};
use ring::rand::{SecureRandom as _, SystemRandom};

use crate::des::TripleDes;
use crate::error::{Error, Result};
use crate::x509::{CONTEXT_0, INTEGER, OID, SEQUENCE, SET, element};

const ITERATIONS: u32 = 2048;
const SALT_BYTES: usize = 8;
const OCTET_STRING: u8 = 0x04;
const NULL: &[u8] = &[0x05, 0x00];
const BMP_STRING: u8 = 0x1e;
/// `[0]` primitive: the encrypted content of an `EncryptedContentInfo`.
const CONTEXT_0_PRIMITIVE: u8 = 0x80;

/// 1.2.840.113549.1.7.1 and 1.2.840.113549.1.7.6.
const DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01];
const ENCRYPTED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x06];
/// pbeWithSHAAnd3-KeyTripleDES-CBC, 1.2.840.113549.1.12.1.3.
const PBE_3DES: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x01, 0x03];
/// pkcs8ShroudedKeyBag and certBag, 1.2.840.113549.1.12.10.1.2 and .3.
const SHROUDED_KEY_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x02];
const CERT_BAG: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x0c, 0x0a, 0x01, 0x03];
/// x509Certificate, 1.2.840.113549.1.9.22.1; friendlyName and localKeyId, 1.2.840.113549.1.9.20 and .21.
const X509_CERTIFICATE: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x16, 0x01];
const FRIENDLY_NAME: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x14];
const LOCAL_KEY_ID: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x15];
/// SHA-1, 1.3.14.3.2.26.
const SHA1: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];

/// What goes into the file.
pub(crate) struct Identity<'a> {
    /// The VPN key, PKCS#8.
    pub(crate) key: &'a [u8],
    /// The person's certificate, DER.
    pub(crate) certificate: &'a [u8],
    /// The intermediate that issued it, DER.
    pub(crate) intermediate: &'a [u8],
    /// The name the keychain shows for the identity.
    pub(crate) name: &'a str,
}

fn too_long() -> Error {
    Error::Refused("the PKCS#12 would be longer than pledge writes".into())
}

fn der(tag: u8, parts: &[&[u8]]) -> Result<Vec<u8>> {
    element(tag, parts).ok_or_else(too_long)
}

fn oid(content: &[u8]) -> Result<Vec<u8>> {
    der(OID, &[content])
}

fn octets(content: &[u8]) -> Result<Vec<u8>> {
    der(OCTET_STRING, &[content])
}

fn integer(value: u32) -> Result<Vec<u8>> {
    let bytes = value.to_be_bytes();
    let from = bytes.iter().position(|b| *b != 0).unwrap_or(3);
    let mut content = bytes[from..].to_vec();
    if content[0] & 0x80 != 0 {
        content.insert(0, 0);
    }
    der(INTEGER, &[&content])
}

/// The password the way PKCS#12 feeds it to the key derivation: UTF-16BE with a terminating zero character.
fn bmp(password: &str) -> Vec<u8> {
    password.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect()
}

/// RFC 7292, appendix B.2, with SHA-1: `length` bytes for purpose `id` (1 key, 2 IV, 3 MAC key).
fn derive(password: &[u8], salt: &[u8], id: u8, length: usize) -> Vec<u8> {
    const V: usize = 64;
    const U: usize = 20;
    let fill = |from: &[u8]| -> Vec<u8> {
        if from.is_empty() {
            return Vec::new();
        }
        from.iter().copied().cycle().take(V * from.len().div_ceil(V)).collect()
    };
    let mut inputs = [fill(salt), fill(password)].concat();
    let mut out = Vec::with_capacity(length.div_ceil(U) * U);
    while out.len() < length {
        let mut hashed = digest(&SHA1_FOR_LEGACY_USE_ONLY, &[&[id; V][..], &inputs].concat());
        for _ in 1..ITERATIONS {
            hashed = digest(&SHA1_FOR_LEGACY_USE_ONLY, hashed.as_ref());
        }
        let block: Vec<u8> = hashed.as_ref().to_vec();
        out.extend(&block);
        // Each V-byte block of the inputs becomes itself plus the hash, repeated to V bytes, plus one, mod 2^(8V).
        let wide: Vec<u8> = block.iter().copied().cycle().take(V).collect();
        for chunk in inputs.chunks_exact_mut(V) {
            let mut carry = 1_u16;
            for (byte, add) in chunk.iter_mut().zip(&wide).rev() {
                let sum = u16::from(*byte) + u16::from(*add) + carry;
                *byte = sum.to_be_bytes()[1];
                carry = sum >> 8;
            }
        }
    }
    out.truncate(length);
    out
}

/// The algorithm identifier of the encryption, with its salt.
fn algorithm(salt: &[u8]) -> Result<Vec<u8>> {
    let parameters = der(SEQUENCE, &[&octets(salt)?, &integer(ITERATIONS)?])?;
    der(SEQUENCE, &[&oid(PBE_3DES)?, &parameters])
}

/// `content` encrypted under `password` and `salt` with the derived key and IV.
fn encrypt(password: &[u8], salt: &[u8], content: &[u8]) -> Result<Vec<u8>> {
    let key: [u8; 24] = derive(password, salt, 1, 24).try_into().map_err(|_| too_long())?;
    let iv: [u8; 8] = derive(password, salt, 2, 8).try_into().map_err(|_| too_long())?;
    Ok(TripleDes::new(&key).encrypt_cbc(&iv, content))
}

fn attribute(kind: &[u8], value: &[u8]) -> Result<Vec<u8>> {
    der(SEQUENCE, &[&oid(kind)?, &der(SET, &[value])?])
}

/// A `SafeBag` of `kind` with `value` and, if `attributes` is not empty, those attributes.
fn bag(kind: &[u8], value: &[u8], attributes: &[Vec<u8>]) -> Result<Vec<u8>> {
    let explicit = der(CONTEXT_0, &[value])?;
    let attributes = attributes.concat();
    if attributes.is_empty() {
        der(SEQUENCE, &[&oid(kind)?, &explicit])
    } else {
        der(SEQUENCE, &[&oid(kind)?, &explicit, &der(SET, &[&attributes])?])
    }
}

fn random(rng: &SystemRandom, bytes: &mut [u8]) -> Result<()> {
    rng.fill(bytes).map_err(|_| Error::Refused("the system's random source gave no salt".into()))
}

/// The PKCS#12 of `identity`, protected by `password`: ASCII, as pledge makes it.
///
/// # Errors
///
/// [`Error::Refused`] if the random source gives no salt, or the content is longer than pledge writes.
pub(crate) fn build(identity: &Identity<'_>, password: &str) -> Result<Vec<u8>> {
    let rng = SystemRandom::new();
    let password = bmp(password);
    let key_id = digest(&SHA1_FOR_LEGACY_USE_ONLY, identity.certificate);
    let name: Vec<u8> = identity.name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let pair =
        [attribute(FRIENDLY_NAME, &der(BMP_STRING, &[&name])?)?, attribute(LOCAL_KEY_ID, &octets(key_id.as_ref())?)?];

    // The certificates, in an encrypted `SafeContents`.
    let certificate_bag = |der_bytes: &[u8], attributes: &[Vec<u8>]| -> Result<Vec<u8>> {
        let value = der(SEQUENCE, &[&oid(X509_CERTIFICATE)?, &der(CONTEXT_0, &[&octets(der_bytes)?])?])?;
        bag(CERT_BAG, &value, attributes)
    };
    let certificates = der(
        SEQUENCE,
        &[&certificate_bag(identity.certificate, &pair)?, &certificate_bag(identity.intermediate, &[])?],
    )?;
    let mut salt = [0_u8; SALT_BYTES];
    random(&rng, &mut salt)?;
    let encrypted = encrypt(&password, &salt, &certificates)?;
    let content = der(
        SEQUENCE,
        &[&integer(0)?, &der(SEQUENCE, &[&oid(DATA)?, &algorithm(&salt)?, &der(CONTEXT_0_PRIMITIVE, &[&encrypted])?])?],
    )?;
    let certificates = der(SEQUENCE, &[&oid(ENCRYPTED_DATA)?, &der(CONTEXT_0, &[&content])?])?;

    // The key, shrouded in the `SafeContents` that is data.
    random(&rng, &mut salt)?;
    let shrouded = encrypt(&password, &salt, identity.key)?;
    let info = der(SEQUENCE, &[&algorithm(&salt)?, &octets(&shrouded)?])?;
    let keys = der(SEQUENCE, &[&bag(SHROUDED_KEY_BAG, &info, &pair)?])?;
    let keys = der(SEQUENCE, &[&oid(DATA)?, &der(CONTEXT_0, &[&octets(&keys)?])?])?;

    let safe = der(SEQUENCE, &[&certificates, &keys])?;
    random(&rng, &mut salt)?;
    let mac_key = derive(&password, &salt, 3, 20);
    let mac = sign(&Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, &mac_key), &safe);
    let algorithm = der(SEQUENCE, &[&oid(SHA1)?, NULL])?;
    let mac = der(
        SEQUENCE,
        &[&der(SEQUENCE, &[&algorithm, &octets(mac.as_ref())?])?, &octets(&salt)?, &integer(ITERATIONS)?],
    )?;
    let authenticated = der(SEQUENCE, &[&oid(DATA)?, &der(CONTEXT_0, &[&octets(&safe)?])?])?;
    der(SEQUENCE, &[&integer(3)?, &authenticated, &mac])
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;
    use crate::testing::TestDir;

    /// A PKCS#8 key and two certificates, made by `openssl` into `dir`.
    fn parts(dir: &TestDir) -> Option<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let run = |args: &[&str]| {
            Command::new("openssl")
                .args(args)
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .ok()
                .filter(|status| status.success())
        };
        run(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", "ec.pem"])?;
        run(&["pkcs8", "-topk8", "-nocrypt", "-in", "ec.pem", "-outform", "DER", "-out", "key.der"])?;
        for (name, subject) in [("leaf", "/CN=leaf"), ("ca", "/CN=ca")] {
            run(&[
                "req",
                "-new",
                "-x509",
                "-key",
                "ec.pem",
                "-subj",
                subject,
                "-days",
                "2",
                "-outform",
                "DER",
                "-out",
                &format!("{name}.der"),
            ])?;
        }
        let read = |name: &str| std::fs::read(dir.path().join(name)).ok();
        Some((read("key.der")?, read("leaf.der")?, read("ca.der")?))
    }

    /// The file `openssl pkcs12` opens with the password, and what it finds in it: the key's and the two
    /// certificates' subjects. `PLEDGE_REQUIRE_OPENSSL=1` makes a missing `openssl` a failure.
    #[test]
    fn openssl_opens_the_file_with_its_password_and_finds_the_key_and_both_certificates() {
        let dir = TestDir::new("pkcs12");
        let Some((key, leaf, ca)) = parts(&dir) else {
            assert!(std::env::var_os("PLEDGE_REQUIRE_OPENSSL").is_none(), "openssl is required and does not work");
            eprintln!("SKIPPED: openssl is not there");
            return;
        };
        let password = "Ab3dEfGh1jKlMn0pQrStUvWxYz456789";
        let file = build(&Identity { key: &key, certificate: &leaf, intermediate: &ca, name: "lab VPN" }, password)
            .expect("built");
        std::fs::write(dir.path().join("out.p12"), &file).expect("write");
        let open = |password: &str, extra: &[&str]| {
            Command::new("openssl")
                .args(["pkcs12", "-in", "out.p12", "-passin", &format!("pass:{password}"), "-nodes"])
                .args(extra)
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .output()
                .expect("openssl")
        };
        let opened = open(password, &[]);
        let text = String::from_utf8_lossy(&opened.stdout).into_owned();
        assert!(opened.status.success(), "{}", String::from_utf8_lossy(&opened.stderr));
        assert!(text.contains("-----BEGIN PRIVATE KEY-----"), "no key: {text}");
        assert_eq!(text.matches("-----BEGIN CERTIFICATE-----").count(), 2, "{text}");
        assert!(text.contains("friendlyName: lab VPN"), "{text}");
        // The key that came out is the one that went in.
        let back = Command::new("openssl")
            .args(["pkcs12", "-in", "out.p12", "-passin", &format!("pass:{password}"), "-nodes", "-nocerts"])
            .current_dir(dir.path())
            .output()
            .expect("openssl");
        std::fs::write(dir.path().join("back.pem"), &back.stdout).expect("write");
        let back = Command::new("openssl")
            .args(["pkcs8", "-topk8", "-nocrypt", "-in", "back.pem", "-outform", "DER"])
            .current_dir(dir.path())
            .output()
            .expect("openssl");
        assert_eq!(back.stdout, key);
        // Another password opens nothing.
        assert!(!open("wrong", &[]).status.success());
        // The form macOS reads: 3DES and a SHA-1 MAC, 2048 iterations.
        let info = open(password, &["-info", "-noout"]);
        let shown = String::from_utf8_lossy(&info.stderr).into_owned();
        assert!(shown.contains("MAC: sha1, Iteration 2048"), "{shown}");
        assert_eq!(shown.matches("PKCS7 Encrypted data: pbeWithSHA1And3-KeyTripleDES-CBC, Iteration 2048").count(), 1);
        assert!(shown.contains("Shrouded Keybag: pbeWithSHA1And3-KeyTripleDES-CBC, Iteration 2048"), "{shown}");
    }
}
