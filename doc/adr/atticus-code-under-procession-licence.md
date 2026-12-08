---
id: atticus-code-under-procession-licence
title: Code taken from Atticus into procession is under MIT OR Apache-2.0
date: 2026-11-18
status: accepted
---

# Code taken from Atticus into procession is under MIT OR Apache-2.0

## Context

Atticus's licence is proprietary, all rights reserved; procession's crates are
`MIT OR Apache-2.0`. The Mac front ends are to be built on Atticus's SwiftUI
views ([`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)),
and pledge takes ideas and some code from Atticus's SSH agent half. Atticus is
the owner's own. Whoever copies cannot decide this.

## Decision

Decided by the owner on 2026-11-18: Atticus's code may be taken into
procession, and what results there is under `MIT OR Apache-2.0` like the rest;
the shared Swift package states that licence. Atticus itself stays as it is,
under its own licence. This covers taking code from Atticus into procession,
nothing else.

## Consequences

- The licence is no longer what stops copying views; the conditions of
  `mac-apps-from-atticus-behind-the-sockets` still do, and anything that
  touches keys waits on the Mac hand checks.

## Corrections

- 2026-12-08: the context says the Mac front ends are to be built on
  Atticus's SwiftUI views, and the consequences that the conditions of
  `mac-apps-from-atticus-behind-the-sockets` are what still stops copying
  views. Since
  [`mac-apps-written-new-without-atticus`](mac-apps-written-new-without-atticus.md)
  (accepted 2026-12-08, the operator's decision) both apps and their frame
  are written new and no view is taken from Atticus. The decision is
  unchanged: what is taken from Atticus, today from its SSH agent half into
  pledge, is under `MIT OR Apache-2.0`.
