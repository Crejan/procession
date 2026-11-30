---
id: host-keys-reach-pledge-as-ssh-host-certificates
title: Host keys reach pledge as SSH host certificates in the services' entries, not as a signed list of hosts' keys
date: 2026-11-30
status: proposed
---

# Host keys reach pledge as SSH host certificates in the services' entries, not as a signed list of hosts' keys

## Context

A service's key is certified by its host's key, so pledge can check a request
only if it knows which key is the host's, and not on the broker's word. From
stage 3 the documents foresee a list of hosts' keys for this, signed by the
issuer with the site CA's key itself, carried by the broker
(`doc/approval-formats.md` section 6.1; `doc/approvals.md` section 10, "the
signed list of hosts' keys stays"). No ADR records that list, so this one
supersedes none. It is not built: pledge reads hosts and their keys from its
own configuration.

The operator decided on 2026-11-28 that the broker keeps a list of services in
which the services enter themselves, that a person sets up pledge from one
bundle, and that every site has its own CA. Such a site gives every converged
host an SSH host certificate, issued by the site's SSH CA, for the very key
that certifies the host's services' keys. A list of hosts' keys would say the
same again, in a form only procession reads, and would need a signing the
site's CA does not do: the site project signs certificates with it and nothing
else.

## Decision

- **A service's entry carries its host's SSH host certificate**
  (`doc/approval-formats.md` section 13). The entry's document is signed by
  the service's key in `service-v1@procession`; the signature carries the
  service's certificate.
- **pledge knows a host's key from a verified entry and from nothing else the
  broker carries.** The host certificate is issued by the site's SSH CA, whose
  key pledge has from the site bundle, names the entry's host and is valid
  now; the entry verifies under the key it certifies.
- **pledge uses only entries that verify**, for the services it offers an
  agent and for the host keys it checks requests against.
- **The site's SSH CA is one anchor of its own in pledge**, beside the TLS root
  and the approvals CA, and never the same key as either. The bundle carries
  exactly one, the site's own, and nothing of an origin's; pledge accepts no
  second SSH CA that has no scope of names. A second one is not simply added,
  because a host is known by its name alone, and of two CAs without a scope
  either vouches for every name: a site's own hosts share names with hosts of
  another site, and each site signs with its own CA.
- **No host that is always on holds the site's SSH CA key**, and never the
  broker's host: as for the approvals CA (`doc/approvals.md` section 10), the
  key is the issuer's, used at a converge and nowhere else. On the broker's
  host it would make which key is a host's rest on the broker again, which
  `doc/approvals.md` section 6 rules out.
- **The list of hosts' keys is dropped**: the document `hosts`, its namespace
  `hosts-v1@procession` and its place in the freeze. The namespace is not used
  for anything else.

## Consequences

- A new host or service needs no new bundle, no converge of the broker for a
  list and no new kind of signature in the site project.
- The broker can withhold an entry or repeat an older one, and can forge none.
  A repeated entry with an old URL fails at the TLS name or at the service's
  own check.
- The site's SSH CA decides which key is a host's for approvals, as it does
  for logins. Whoever holds it and the broker can pass off a key as a host's,
  as whoever held the site CA's key and the broker could with the list; a
  broker that is not taken over refuses a key that is not the one its site
  file has for the host. It cannot approve anything: the approvals CA is
  another key.
- `doc/approvals.md` names only the site CA (of approvals) where it says who
  holds a CA's key; with this decision it says the same of the SSH CA.
- A host whose certificate lapsed drops out of pledge's services, and its
  requests are refused, until the host's next converge.
- A host that left the site has a certificate that still verifies until it
  ends. As with the list, this is harmless by itself: the broker drops its
  entry and passes on nothing from a host it does not know.
- An SSH host certificate names a host by more than one name (its name in the
  site project and its DNS names). A host whose DNS name is another host's
  name could enter services as the other. Within one site the site project
  refuses such a clash. Across an origin it cannot, which is why pledge has
  the site's own SSH CA and no origin's.
- A site without an SSH CA has no such entries. Every site has one, by the
  operator's decision; pledge's configuration of hosts stays for stages 1
  and 2.
- The open question of `doc/approval-formats.md` section 6.1, whether the site
  CA certifies a service's key instead, is not needed to remove the list any
  more: the host's key goes on certifying it.
