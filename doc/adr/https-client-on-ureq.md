---
id: https-client-on-ureq
title: The one https client is ureq 3, blocking, pinned to an exact version and disarmed
date: 2026-11-18
status: accepted
---

# The one https client is ureq 3, blocking, pinned to an exact version and disarmed

## Context

`doc/approvals.md` section 10 decides that `pact` uses an HTTP client crate
instead of one written here. `pact` holds a key, waits on a stream that stays
open while a person decides, and must not follow anything a server or the
environment suggests. p-lace's host side has the same need when it sends a token
to its server. Options considered: `ureq` 3 (blocking, `rustls` with `ring`);
`reqwest` blocking (pulls `tokio`, `hyper`, `h2`, `tower` for at most a few
requests at a time); `minreq` (small, no streaming); a hand-written client over
`httparse` of about 400 lines, exactly the subset needed but with no audience
that reviews it.

## Decision

`ureq` 3, blocking, with the TLS rules in `p_act::https` (feature
`https-client`), for every program that sends an https request to a server it
names. No redirect is followed and no proxy is taken from the environment.
`pact` builds one agent per call and sends no `User-Agent` and no
`Accept-Encoding`; place's host commands keep one agent per client and send
`ureq`'s `User-Agent`. TLS is 1.3 only with exactly one root from
a PEM, set through a crypto provider with only the TLS 1.3 suites. `ureq` is
pinned to an exact version because this rests on two APIs it does not promise to
keep (the crypto provider setting and `Agent::with_parts`).

## Consequences

- Correct HTTP/1.1 (chunked, header limits, TLS) without a client of our own.
- `ureq`'s per-read timeout serves as `pact`'s idle timeout, and
  `Agent::shutdown` is how a model's cancel closes the connection.
- An upgrade of `ureq` is a change of its own, checked against `pact`'s test of a
  TLS 1.2-only server and the tests over the Unix-socket seam.
- A crate that uses `p_act::https` uses the same `ureq`: the version is part of
  the contract.
