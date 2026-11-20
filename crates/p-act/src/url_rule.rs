//! The rule for a URL that a program of this system connects to: **one implementation, with no dependency and no feature**, for
//! everyone who reads or writes a URL that will be used to send something (`pact`'s bundle, pledge when it hands one over,
//! `p-lace`'s host side when it sends a bearer token to its server).
//!
//! Plain `http` only to a loopback literal (an IPv4 address in the strict dotted form of four decimal octets in 127.0.0.0/8, or
//! exactly `::1`); otherwise `https` and a DNS name, never an IP literal. See [`check_url`].

const MAX_URL: usize = 2048;

/// Whether `host` is a loopback **literal**: an IPv4 address in the strict dotted form of four decimal octets that is in
/// 127.0.0.0/8, or exactly `::1`. Nothing else is one: not `localhost` (a name), not the short, hex, integer or mapped forms.
pub fn is_loopback_literal(host: &str) -> bool {
    host == "::1" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.octets()[0] == 127)
}

/// Whether `host` is a DNS name: labels of letters, digits and hyphens, none empty, none longer than 63 characters, none
/// starting or ending with a hyphen, at most 253 characters in all, **no trailing dot**, and a last label that is not all
/// digits (so no IP address in any spelling, `2130706433` and `0x7f.1` included, is taken for a name).
pub fn is_dns_name(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let mut last = "";
    for label in host.split('.') {
        let ok = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !ok {
            return false;
        }
        last = label;
    }
    !last.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `url` is one a bundle may name for a service: the rules of the document, **one function for everyone who reads or
/// writes a bundle** (`pact` when it starts, and whoever hands a bundle over, so that a person is told then and not by an
/// agent that will not start). `https`, or plain `http` only to a loopback literal ([`is_loopback_literal`]: an IPv4 address
/// of 127.0.0.0/8 in the strict dotted form, or `::1`); a URL off loopback names a DNS name ([`is_dns_name`]) and never an IP
/// literal; no credentials, no control or non-ASCII character, no fragment. `localhost` is a name, so it needs `https`.
///
/// # Errors
/// The rule it breaks, in words that never hold the URL.
pub fn check_url(url: &str) -> Result<(), &'static str> {
    if url.len() > MAX_URL || url.bytes().any(|b| b <= b' ' || b == 0x7f || !b.is_ascii()) {
        return Err("it is too long or has a space, control or non-ASCII character");
    }
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("it is not an http or https url");
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if rest[end..].contains('#') {
        return Err("it has a fragment");
    }
    if authority.contains('@') {
        return Err("it has credentials");
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        authority
            .rsplit_once(':')
            .map_or(authority, |(h, port)| if port.bytes().all(|b| b.is_ascii_digit()) { h } else { authority })
    };
    if host.is_empty() {
        return Err("it has no host");
    }
    if is_loopback_literal(host) {
        return Ok(());
    }
    if !https {
        return Err("plain http is for an IP address of loopback only (127.0.0.0/8 or ::1)");
    }
    if !is_dns_name(host) {
        return Err("an https url off loopback must name a DNS name, not an IP address or any other form");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_is_one_function_and_says_the_same_to_everyone() {
        for (url, ok) in [
            ("http://127.0.0.1:8443/mcp", true),
            ("http://127.255.255.254/x", true),
            ("http://[::1]:8080/mcp", true),
            ("https://place.example/mcp", true),
            ("https://127.0.0.1/mcp", true),
            ("https://[::1]/mcp", true),
            ("http://localhost/mcp", false),
            ("http://place.example/mcp", false),
            ("http://10.0.0.1/mcp", false),
            ("http://127.1/mcp", false),
            ("http://[::ffff:127.0.0.1]/mcp", false),
            ("https://10.0.0.1/mcp", false),
            ("https://[2001:db8::1]/mcp", false),
            ("https://2130706433/mcp", false),
            ("https://place.example./mcp", false),
            ("https://-a.example/mcp", false),
            ("https://user:pw@place.example/mcp", false),
            ("https://place.example/mcp#x", false),
            ("ftp://place.example/", false),
            ("https://", false),
        ] {
            assert_eq!(check_url(url).is_ok(), ok, "{url}: {:?}", check_url(url));
        }
        // The words name the rule and never hold the URL.
        for url in ["http://secret.example/x", "https://10.9.8.7/secret"] {
            let why = check_url(url).unwrap_err();
            assert!(!why.contains("secret") && !why.contains("10.9.8.7"), "{why}");
        }
        assert!(is_loopback_literal("127.0.0.1") && is_loopback_literal("::1") && !is_loopback_literal("localhost"));
        assert!(is_dns_name("a.b.example") && !is_dns_name("1.2.3") && !is_dns_name("a..b"));
    }
}
