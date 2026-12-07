---
id: preserve-serves-only-its-own-uid
title: The preserve daemon serves only peers of its own uid
date: 2026-11-18
status: accepted
---

# The preserve daemon serves only peers of its own uid

## Context

The daemon's socket lies in a directory of the daemon's user, mode 0700. A
`restore` writes to a path the client names. A daemon that runs as root and
served another uid, or an operators' group, would let that client write
anywhere as root. A front end must not rest on a peer's code signature
alone; a uid read from the kernel needs no signature.

## Decision

- A peer is served only if its uid, read from the kernel at accept, is the
  daemon's own. Root and every other uid are dropped. There is no operators'
  group.
- A peer whose credentials cannot be read is dropped and told nothing.

## Consequences

- A per-user daemon on a workstation is reached by that user; a host daemon
  is reached by the user it runs as, and by root only if it runs as root.
- Nothing over the socket widens what that user can do without it.
- The macOS snapshot source needs a root helper beside the per-user daemon;
  its protocol is a separate one, and this rule does not cover it.

## Corrections

- 2026-12-06: under Consequences, "Nothing over the socket widens what that
  user can do without it" holds on Linux only. On a Mac preserve's code
  signature carries Full Disk Access (`crates/p-reserve/SPEC.md:310`) and the
  bound key pledge offers it alone (`crates/p-ledge/SPEC.md:1244-1247`), which
  other programs of the same user lack, so a request that hands a peer a
  repository's contents or points preserve at a target the peer names widens
  what that peer can do. The draft `what-widens-on-preserves-socket` in
  `doc/adr/` names those requests and their checks. The decision is unchanged.
- 2026-12-07: the draft named in the entry above is accepted as
  [`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md):
  on a Mac reading a repository's contents needs the person's yes, and a
  target comes from pledge, never from the peer. The decision is unchanged.
