---
id: a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle
title: The site CA's revocation list reaches pact in the agent's bundle as tls_crl, through the broker and pledge
date: 2026-12-17
status: accepted
---

# The site CA's revocation list reaches pact in the agent's bundle as tls_crl, through the broker and pledge

Accepted on 2026-12-17 by the mayor, as working out the operator's decision of
2026-11-20 in `doc/approvals.md` ("decided in principle", the operator's commit
468343d): the draft as it stands, with the list carried in a message of its own
(`tls-crl`, A1, not a member of the standing), with pledge also checking the
broker's certificate against the list, and with the list bounded at 16 KiB. A
list past its time is used and reported and never stops anything.

## Context

What is decided, and holds unchanged here (`doc/approvals.md:714-722`, the
operator's commit of 2026-11-20):

- Neither the signer (`pact`) nor a service fetches anything. What stops a
  host is that it leaves the site's hosts; a bundle lives at most a day.
- Stage 3: the authority's revocation list is a file on the broker's host,
  handed by the broker **unjudged** to every signed-in pledge, **verified by
  pledge under the TLS root**, and written into every bundle as a new
  optional member `tls_crl`.
- **A list past its time is still used and said so, and never stops
  anything by being old.** This is not fail-closed, and it is decided. A rule
  that stopped every agent call of a site because the broker's copy is late
  would make the list's writer a single point of failure for every approval
  path; the bound on a late list is the life of the host certificate
  (30 days, `doc/approvals.md:569`).

"The bundle" is the **agent's bundle**, the configuration line `pact` reads
on standard input, beside `tls_root`
([agent-bundle-on-standard-input](agent-bundle-on-standard-input.md);
`crates/p-act/doc/pact.md:61-65`). It is not the person's site bundle of
`doc/approval-formats.md` section 10: that is read once at `pledge setup`
and could not carry a list that changes.

What the site has (fundament at `f358c7ec`,
`collections/ansible_collections/fundament/core/plugins/action/site_ca_sign.py`):
the site CA that issues the host certificates, whose certificate is the
bundle's `tls_root`, signs **one** CRL itself (kind `crl`): PEM, issuer the
CA's subject, `CRLNumber` the signing time in seconds, an authority key
identifier, `nextUpdate` a configured number of days ahead. There is no
intermediate between the root and a host certificate, so one list covers
every host certificate.

What `pact` does today with TLS: the name verified is the URL's host, under
the bundle's one root, TLS 1.3 only; every TLS refusal is `unavailable`,
nothing sent (`crates/p-act/doc/pact.md:179-181`). Its client is `ureq` on
`rustls` 0.23 (`crates/p-act/src/https.rs:49-56`); `rustls`'s verifier for
servers takes CRLs, with a policy for an expired list and for a certificate
whose issuer has no list.

What the broker can send a pledge: messages of a closed list; a receiver
answers an unknown `type` with `error` `unknown-type` and closes
(`doc/approval-connections.md:168-171`). `carried` exists for documents the
broker did not sign, but its form is an SSH signature in a namespace
(`doc/approval-connections.md:711-715`), which an X.509 CRL is not.

### What is protected

The connection from `pact` to a service: privacy of the call, and the
outcome a model is told, which is not signed (`doc/approvals.md:698-700`).
From whom: someone holding the key of a host certificate that the site has
revoked while the host stays in the site (a leaked key, a host re-keyed), on
the network path between a sandbox and that host. Today they can stand in
for that host's name toward every agent until the certificate ends, up to 30
days. With the list: until the next bundle after the list reached the
broker, at most a day plus the broker's reread. The calls stay signed and a
clearance stays the broker's, so the list protects reading and the outcome,
not who may act.

## Decision

### A. The carrier from the broker to pledge

| | (A1) a message of its own, `tls-crl` | (A2) a member of the standing | (A3) a `carried` in a new namespace |
|---|---|---|---|
| form | `{"schema_version":1,"type":"tls-crl","crl":"<PEM>"}`, after the standing and the `carried` entries at sign-in, and once when the broker's file changed | the PEM inside the broker-signed standing | `doc`/`doc_sig` as an SSH signature |
| costs | one message type | the standing (64 KiB) is made again at every block and refresh; the broker signs what it may not judge | does not fit: the CRL's signature is X.509, not SSHSIG |
| protects | "unjudged" holds in its form: the broker's signature is not on it, pledge's check is the one that counts | nothing more: a broker signature adds no trust to a list the root signed | |

### B. What pledge keeps and checks

Pledge accepts a list only if: one PEM block `X509 CRL`, at most 16 KiB of
DER; version 2; its signature verifies under the key of `tls_root`; its
issuer is that certificate's subject; it has a `CRLNumber`. Of two good
lists it keeps the one with the higher `CRLNumber` and ignores an equal or
lower one (records that), so neither a broker nor a replay can put an older
list back. It keeps the list in its state directory and writes it into every
bundle it makes from then on, also while not connected. A list that fails a
check is not kept, the held one stays, and the record says why.
`pledge status` shows the list's number, `thisUpdate`, `nextUpdate` and, past
`nextUpdate`, that it is past its time.

A deleted state file widens until the next sign-in, which sends the list
again. This is the case the proposed
[pledge-state-files-against-a-file-alone-widens-nothing](../../crates/p-ledge/adr/pledge-state-files-against-a-file-alone-widens-nothing.md)
is about; it is named here and settled there.

### C. What pact does

`tls_crl`: optional, a string, exactly one PEM `X509 CRL` block, as `tls_root`
is one PEM certificate. `pact`
checks the list's signature under `tls_root` as pledge does, and refuses the
bundle whole if it fails. It hands the list to the server verifier for the
end entity only, with an expired list **used** (the decided rule) and a
certificate without a list for its issuer allowed (there is one issuer). A
service whose certificate is on the list is a TLS refusal, so `unavailable`,
nothing sent. A list past `nextUpdate` is said once, on standard error, at
start.

Whether `ureq`'s `TlsConfig` takes a verifier with CRLs is to be checked by
the builder; if not, `pact`'s HTTPS connector is built on `rustls` directly,
as `crates/p-act/src/broker_tls.rs` already is.

### D. The broker

An optional member of its configuration, `tls_crl`, a path (the name the
fundament note gave it). Read at start and again by the sweep at most once a
minute when the file's metadata changed, as the certificates' directory is
(`crates/p-age/src/config.rs:100-103`). The broker judges only the form: one
PEM `X509 CRL` block, at most 16 KiB of DER; it does not verify it and never
says a host is revoked. A file that fails the form is not taken, the held
one stays, one line on standard error. `page status` shows `tls crl: number
N, next update T` (read, not verified) so that the site's monitoring can
alert on a list near its time; it is no condition and changes no exit code.

### E. Older releases

An older pledge answers `tls-crl` with `unknown-type` and the link closes; an
older `pact` refuses a bundle with an unknown member. So a site sets the
broker's `tls_crl` only when its pinned pledge release and the `pact` of its
sandbox hosts read it, and learns that by a finding as for `backup`
([a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup](a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup.md)).
How a sandbox host's `pact` release is chosen was not checked for this draft.

### Recommendation

A1, B, C, D and E as above. Services get no list and check none: a service
presents a certificate and verifies no client's (`doc/approvals.md:701-704`),
so a list on a host with services is read by nothing of procession's.

Whether pledge also checks the broker's own certificate against the list it
holds: recommended yes, with the same verifier settings. The broker's
certificate is under the same root, and a revoked broker certificate is the
case the list exists for. A pledge whose list revokes the current broker
certificate cannot connect, which is right: the site re-issues it.

## Consequences

- fundament writes the CRL of `site_ca_sign` kind `crl` as one file on the
  broker's host, readable by the broker's user, written by rename, and names
  it in the broker's `tls_crl`; nothing on other hosts for procession. It
  drops a serial from the list once that certificate has ended, so the list
  stays within 16 KiB. Its monitoring watches `nextUpdate` (from
  `page status` or the file).
- A revoked host certificate stops reaching agents within a bundle's life
  after the broker took the list, not within the certificate's 30 days.
- The bundle's bound (`crates/p-act/src/limits.rs:44`, 64 KiB) holds a list
  of 16 KiB beside key, certificate and services; whether the services of a
  large site still fit is checked with the build.
- `doc/approval-connections.md` gets the message, `crates/p-act/doc/pact.md`
  the member, `crates/p-ledge/SPEC.md` and `crates/p-age/SPEC.md` their
  parts, with the build.
