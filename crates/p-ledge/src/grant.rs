//! The digest of a delegation's grant (`doc/approval-formats.md`, section 3.1): pledge puts it into the agent's
//! certificate at issuing and recomputes it from its stored entry at every request, so that a changed entry is refused
//! (`doc/adr/a-delegations-grant-is-fixed-in-its-certificate.md`).

use p_act::sign::{Certificate, GRANT_EXTENSION};
use ring::digest::{Context, SHA256};
use ring::rand::{SecureRandom as _, SystemRandom};

use crate::agent::wire::put_string;
use crate::delegations::{DelegatedService, RatingWords};
use crate::narrowing::Narrowing;

const LABEL: &[u8] = b"grant-digest-v1@procession\0";
const VERSION: &[u8] = b"grant-v1@procession";
const SALT_BYTES: usize = 32;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A salt as it is kept: 64 lower-case hex digits.
fn salt_bytes(text: &str) -> Option<[u8; SALT_BYTES]> {
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    if text.len() != 2 * SALT_BYTES {
        return None;
    }
    let mut salt = [0_u8; SALT_BYTES];
    for (byte, pair) in salt.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(salt)
}

/// A new random salt, as it is kept. `None` if the system gives no random bytes.
pub(crate) fn new_salt() -> Option<String> {
    let mut salt = [0_u8; SALT_BYTES];
    SystemRandom::new().fill(&mut salt).ok()?;
    Some(hex(&salt))
}

fn strings<'a>(items: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for item in items {
        put_string(&mut out, item);
    }
    out
}

fn canonical(
    automatic: &RatingWords,
    ask: &RatingWords,
    services: &[DelegatedService],
    narrowings: &[Narrowing],
) -> Vec<u8> {
    let ceiling = |w: &RatingWords| strings([w.exposure.as_bytes(), w.damage.as_bytes(), w.disruption.as_bytes()]);
    let mut sorted: Vec<&DelegatedService> = services.iter().collect();
    sorted.sort_unstable();
    sorted.dedup();
    let services = strings(sorted.iter().flat_map(|s| [s.host.as_bytes(), s.name.as_bytes()]));
    let mut sorted: Vec<&Narrowing> = narrowings.iter().collect();
    sorted.sort_unstable();
    sorted.dedup();
    let narrowings = strings(sorted.iter().flat_map(|n| {
        [&n.host, &n.name, &n.action, &n.position]
            .map(String::as_bytes)
            .into_iter()
            .chain([n.form.word().as_bytes(), n.value.as_bytes()])
    }));
    strings([VERSION, &ceiling(automatic), &ceiling(ask), &services, &narrowings])
}

/// The value of `grant@procession` for this grant under `salt`. `None` if `salt` is not 64 lower-case hex digits.
pub(crate) fn digest(
    salt: &str,
    automatic: &RatingWords,
    ask: &RatingWords,
    services: &[DelegatedService],
    narrowings: &[Narrowing],
) -> Option<String> {
    let mut context = Context::new(&SHA256);
    context.update(LABEL);
    context.update(&salt_bytes(salt)?);
    context.update(&canonical(automatic, ask, services, narrowings));
    Some(hex(context.finish().as_ref()))
}

/// Whether `certificate` carries exactly `digest` as its grant. p-act's reader refuses a second such extension.
pub(crate) fn carries(certificate: &Certificate, digest: &str) -> bool {
    certificate.extensions.iter().any(|(name, value)| name == GRANT_EXTENSION && value == digest.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::narrowing::Form;

    #[test]
    fn the_digest_of_a_grant_is_the_one_the_formats_describe() {
        let words =
            |e: &str, d: &str, s: &str| RatingWords { exposure: e.into(), damage: d.into(), disruption: s.into() };
        let service = |host: &str, name: &str| DelegatedService { host: host.into(), name: name.into() };
        // Given out of order and one twice: written sorted, once. Computed apart from this code, from the page alone.
        let services = [
            service("b.example", "probe"),
            service("a.example", "probe"),
            service("b.example", "player"),
            service("a.example", "probe"),
        ];
        let salt: String = (0..32).map(|n| format!("{n:02x}")).collect();
        let of = |narrowings: &[Narrowing]| {
            let automatic = words("internal", "recoverable", "brief");
            digest(&salt, &automatic, &words("secret", "lasting", "outage"), &services, narrowings)
        };
        assert_eq!(of(&[]).as_deref(), Some("0d4c11db80079776af9cb0bc6bc2c249ac955fe5d28f6bceb67f2aec3636692d"));
        // The same with narrowings, out of order and one twice; "ab" begins "abc", "é" sorts by its bytes.
        let narrowing = |host: &str, action: &str, position: &str, form: Form, value: &str| Narrowing {
            host: host.into(),
            name: "probe".into(),
            action: action.into(),
            position: position.into(),
            form,
            value: value.into(),
        };
        let (a, b) = ("a.example", "b.example");
        let narrowings = [
            narrowing(b, "mail send", "to", Form::Pattern, "a.c"),
            narrowing(a, "mail send", "to", Form::Pattern, r"gastown\.[a-z-]+"),
            narrowing(a, "mail send", "to", Form::Exact, "é"),
            narrowing(a, "mail send", "to", Form::Exact, "abc"),
            narrowing(a, "mail send", "to", Form::Exact, "ab"),
            narrowing(a, "mail reply", "to", Form::Exact, "ab"),
            narrowing(a, "mail send", "subject", Form::Exact, "z"),
            narrowing(a, "mail send", "to", Form::Exact, "ab"),
        ];
        assert_eq!(
            of(&narrowings).as_deref(),
            Some("8c84b6e6115323b5f81e36dab0c9a1c477dbec7c996dca8e4fc24963c826e222")
        );
    }
}
