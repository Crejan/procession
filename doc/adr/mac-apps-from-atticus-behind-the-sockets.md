---
id: mac-apps-from-atticus-behind-the-sockets
title: Two Mac apps from one Swift code base built on Atticus's front end, only behind socket protocols that carry everything a front end needs
date: 2026-11-18
status: superseded
superseded-by: mac-apps-written-new-without-atticus
---

# Two Mac apps from one Swift code base built on Atticus's front end, only behind socket protocols that carry everything a front end needs

## Context

The owner asked whether Atticus's SwiftUI front end can become the Mac front
end of procession, with the Rust programs behind it. Most of its views and view
models know only protocols; what is behind the protocols is the program itself
(the app process is the SSH agent and the scheduler, and learns what a backup
does by tailing a log), so that layer is dropped, not ported. Some views still
reach past the protocols: the snapshot browser drives the engine class, the
exclude store and its rules are read and written by views, a view model writes
the prune marker, and the access history is an in-memory object. Taking the
front end overturns the recommendation of web views in
`crates/p-reserve/SPEC.md`, which calls native per-platform apps tolerable only
because the app holds no logic. A Linux desktop later can only reuse what
crosses the sockets. pledge's app shows a person what they are about to
approve; Atticus's app links an updater that fetches and installs code.

## Decision

Decided on 2026-11-18 (the owner for the two apps; the designer for the rest):

- **Two apps from one Swift code base**: a package with what both need (the
  socket client, the components, the window and menu bar frame) and two
  targets. pledge's app is small: keys, programs, delegations, the record.
  preserve's app is Atticus's panes, and for its one setup flow a client of
  pledge's `control.sock` for exactly `keys.create` of a bound key and
  `keys.list`, by a rule per command and peer on that socket.
- **Atticus's front end becomes preserve's Mac front end**, and gives pledge's
  app its frame, only after the logic still in its views and view models has
  moved into the daemons and the socket protocols meet these ten requirements:
  1. Everything a front end shows comes over the socket; no front end reads a
     file of the daemon's (for pledge: a command for the record).
  2. State, then events: a status and lists that give the whole present state,
     and a subscription whose events keep it current; no event is the only
     carrier of a fact.
  3. Codes and values, not sentences, except the fields of a request or a
     signing request, shown as signed.
  4. No nouns of one platform in the messages; per key, who performs the
     presence check.
  5. A dialog is a message, and the protocol says what an answer is worth:
     where the key enforces presence, a front end can decline and never
     approve.
  6. Long work has an identifier, progress as events and a cancel; closing a
     connection cancels only what was asked as bound to it.
  7. Several front ends at once: events go to all; a question is answered once
     and the others are told it closed.
  8. Nothing rests on the peer's code signature alone; what widens something
     has a check of its own.
  9. A front end older or newer than its daemon: the status says what this
     daemon can do.
  10. Paths are the daemon's; a front end does not assume it can see them.
- The dialog for a request is not the app: it is pledge's own dialog process
  ([`mac-process-split`](../../crates/p-ledge/adr/mac-process-split.md)).

## Consequences

- No view is copied before the conditions hold; the licence is
  [`atticus-code-under-procession-licence`](atticus-code-under-procession-licence.md).
- `control.sock` gains a rule per command and peer, the record over the socket,
  events and a status that lists commands; p-reserve's protocol answers the ten
  points one by one.
- A second front end for Linux remains to be written; the ten points keep it
  possible.
- One menu bar item and one install are given up; the second target can still
  present itself inside the first later.

## Corrections

- 2026-12-07: under Decision, the first bullet names `keys.create` of a bound
  key and `keys.list` as all preserve's app may ask of pledge's
  `control.sock`. Since
  [`a-mac-gets-its-backup-target-from-the-site-bundle`](a-mac-gets-its-backup-target-from-the-site-bundle.md)
  (accepted 2026-12-07) it is also `backup.target`, and `status` with only
  the version, the release, the commit and the protocol (requirement 9;
  `crates/p-ledge/SPEC.md` section 7, "The rule per command and peer"). The
  preserve daemon itself is admitted for `backup.target` only
  ([`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md),
  point 5). The decision is unchanged.
- 2026-12-07: the same bullet's `keys.create` is no longer asked. Since
  [`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md)
  (accepted 2026-12-07, point 4) pledge makes preserve's bound key at its own
  setup, and preserve's app is admitted on `control.sock` for `status`,
  `keys.list` and `backup.target` only. The decision is unchanged: two apps,
  and the rule per command and peer, which is narrower.
