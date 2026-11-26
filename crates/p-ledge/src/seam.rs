//! pledge's key holder behind `p_act::sshsig`'s seam: the holder signs bytes and knows nothing of what they
//! mean; the SSHSIG's data and file are assembled by `p-act`, for approvals, the connection document and
//! the probe a certificate is checked with.

use std::sync::Mutex;
use std::time::Duration;

use p_act::sign::{Namespace, SignError};
use p_act::sshsig::{HolderSigner, KeyHolder, RawSignature, SshsigSigner};

use crate::agent::wire::Reader;
use crate::dialog::Wait;
use crate::holder::{Ask, Ending, Failure};
use crate::shared::Shared;

/// How long a signature that is not part of a request may wait for the person: a login's dialog time.
const SIGN_WAIT: Duration = crate::shared::LOGIN_DIALOG;

/// A key of the holder, signing under `signing` (its plain public blob) and standing in the signature as
/// `shown` (the same blob, or the certificate the site CA made for it). How the holder's call ended, if it
/// did not sign, is kept in `ending`.
struct HolderKey<'a> {
    shared: &'a Shared,
    signing: &'a [u8],
    shown: &'a [u8],
    ask: &'a Ask<'a>,
    ending: Mutex<Option<Ending<()>>>,
}

impl KeyHolder for HolderKey<'_> {
    fn key_blob(&self) -> Vec<u8> {
        self.shown.to_vec()
    }

    fn sign_raw(&self, data: &[u8]) -> Result<RawSignature, SignError> {
        let holder_error = |why: &str| SignError::Holder(why.to_owned());
        let ending = self.shared.holder.lock().map_err(|_| holder_error("the key holder is not there"))?.sign(
            self.signing,
            data,
            self.ask,
        );
        let blob = match ending {
            Ending::Done(blob) => blob,
            other => {
                if let Ok(mut kept) = self.ending.lock() {
                    *kept = Some(other.map(drop));
                }
                return Err(holder_error("the key holder did not sign"));
            }
        };
        raw_from_blob(&blob).ok_or_else(|| holder_error("the key holder's signature does not read"))
    }
}

/// The holder answers with an SSH signature blob (what the SSH agent protocol needs too): `string(type)` and
/// `string(signature)`, an Ed25519 signature's 64 bytes or an ECDSA `string(mpint r) string(mpint s)`.
fn raw_from_blob(blob: &[u8]) -> Option<RawSignature> {
    let mut reader = Reader::new(blob);
    let kind = reader.string()?;
    let body = reader.string()?;
    match kind {
        b"ssh-ed25519" => Some(RawSignature::Ed25519(body.try_into().ok()?)),
        b"ecdsa-sha2-nistp256" => {
            let mut parts = Reader::new(body);
            let mut fixed = [0_u8; 64];
            for half in fixed.chunks_mut(32) {
                let mpint = parts.string()?;
                let number = mpint.strip_prefix(&[0]).unwrap_or(mpint);
                half[32usize.checked_sub(number.len())?..].copy_from_slice(number);
            }
            Some(RawSignature::EcdsaP256Fixed(fixed))
        }
        _ => None,
    }
}

/// The armoured SSHSIG of `message` in `namespace`, made by the holder's key `signing` and carrying `shown`,
/// with `ask` for a key that asks. Any ending but a signature is passed on as the holder gave it.
pub fn sign_asking(
    shared: &Shared,
    signing: &[u8],
    shown: &[u8],
    namespace: Namespace,
    message: &[u8],
    ask: &Ask<'_>,
) -> Ending<String> {
    let key = HolderKey { shared, signing, shown, ask, ending: Mutex::new(None) };
    let signer = HolderSigner(key);
    match signer.sign(namespace, message) {
        Ok(armoured) => Ending::Done(armoured),
        Err(e) => signer
            .0
            .ending
            .lock()
            .ok()
            .and_then(|mut kept| kept.take())
            .map_or_else(|| Ending::Failed(Failure::holder(e.to_string())), |ending| ending.map(|()| String::new())),
    }
}

/// [`sign_asking`] with `words`, waiting a login's dialog time; `None` unless it signed.
pub fn sign(
    shared: &Shared,
    signing: &[u8],
    shown: &[u8],
    namespace: Namespace,
    message: &[u8],
    words: &str,
) -> Option<String> {
    let wait = Wait::up_to(SIGN_WAIT);
    sign_asking(shared, signing, shown, namespace, message, &Ask { words, wait: &wait }).done()
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use p_act::sign::Namespace;

    use super::sign;
    use crate::agent::wire::{put_string, put_u32};
    use crate::approvals_tests::Lab;

    /// pledge's own writer before the seam (its `sshsig.rs`), kept here as the reference the seam must equal.
    fn the_old_writer(public_blob: &[u8], namespace: &str, message: &[u8], signature_blob: &[u8]) -> String {
        let mut data = b"SSHSIG".to_vec();
        put_string(&mut data, namespace.as_bytes());
        put_string(&mut data, b"");
        put_string(&mut data, b"sha512");
        put_string(&mut data, ring::digest::digest(&ring::digest::SHA512, message).as_ref());
        let _ = data;
        let mut blob = b"SSHSIG".to_vec();
        put_u32(&mut blob, 1);
        put_string(&mut blob, public_blob);
        put_string(&mut blob, namespace.as_bytes());
        put_string(&mut blob, b"");
        put_string(&mut blob, b"sha512");
        put_string(&mut blob, signature_blob);
        let body = STANDARD.encode(&blob);
        let mut out = String::from("-----BEGIN SSH SIGNATURE-----\n");
        for line in body.as_bytes().chunks(70) {
            out.push_str(&String::from_utf8_lossy(line));
            out.push('\n');
        }
        out.push_str("-----END SSH SIGNATURE-----\n");
        out
    }

    #[test]
    fn for_an_ed25519_key_the_approval_is_byte_for_byte_what_pledge_wrote_before_the_seam() {
        let lab = Lab::new();
        let shared = &lab.rig.shared;
        let key = shared.key_with_purpose("confirmed").expect("key");
        let request = b"a request's bytes";
        let mut data = b"SSHSIG".to_vec();
        put_string(&mut data, b"approval-v1@procession");
        put_string(&mut data, b"");
        put_string(&mut data, b"sha512");
        put_string(&mut data, ring::digest::digest(&ring::digest::SHA512, request).as_ref());
        let wait = crate::dialog::Wait::up_to(std::time::Duration::from_secs(60));
        let ask = crate::holder::Ask { words: "words", wait: &wait };
        let blob = shared.holder.lock().expect("holder").sign(&key.blob, &data, &ask).done().expect("signs");
        let before = the_old_writer(&key.blob, "approval-v1@procession", request, &blob);
        let after = sign(shared, &key.blob, &key.blob, Namespace::Approval, request, "words").expect("signs");
        assert_eq!(after, before, "Ed25519 signatures are deterministic: the same bytes");
    }
}
