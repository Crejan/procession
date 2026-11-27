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
