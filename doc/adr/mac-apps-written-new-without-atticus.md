---
id: mac-apps-written-new-without-atticus
title: Two Mac apps from one Swift code base, written new without Atticus, only behind socket protocols that carry everything a front end needs
date: 2026-12-08
status: accepted
supersedes: mac-apps-from-atticus-behind-the-sockets
---

# Two Mac apps from one Swift code base, written new without Atticus, only behind socket protocols that carry everything a front end needs

## Context

The record this one replaces,
[`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)
(accepted 2026-11-18, with two corrections of 2026-12-07), decided two Mac
apps from one Swift code base, ten requirements on the socket protocols, and
that pledge's dialog is not the app. It also decided that Atticus's SwiftUI
front end becomes preserve's Mac front end and gives pledge's app its frame,
once the logic still in Atticus's views had moved into the daemons.

Atticus's code is not in the guest where procession is built. pledge's app
and the frame both apps share were written new without it (`mac/apps/`; its
`README.md` says that nothing of Atticus is in there). The operator was asked
how Atticus's source reaches the guest: as a reference to read only, only the
front end's sources through the operator's branch, or not at all, with the
panes written new.

## Decision

Decided by the operator on 2026-12-08, verbatim, with two tracker identifiers
left out where the brackets stand: "c. The operator, 2026-12-08: the views of
preserve's app and the frame of pledge's app are written new, without Atticus
[...]. The record mac-apps-from-atticus-behind-the-sockets is superseded on
that point: the designer drafts the change, and [the work on preserve's app]
goes on without waiting for Atticus."

The record replaced is superseded on that point only. What it decided
otherwise stands and is stated here again, with its two corrections, so that
this record can be read alone. The ten requirements keep their numbers.

- **Written new, without Atticus.** No view, view model or frame is taken
  from Atticus into either app. preserve's app is built from what
  `crates/p-reserve/SPEC.md` and `crates/p-reserve/doc/socket-protocol.md`
  carry, and from nothing else; where only Atticus described a thing, it is
  decided anew or named as open.
- **Two apps from one Swift code base**: a package with what both need (the
  socket client, the components, the window and menu bar frame) and two
  targets. pledge's app is small: keys, programs, delegations, the record.
  preserve's app shows preserve's daemon over its socket. For its one setup
  flow it is a client of pledge's `control.sock` for exactly `status` (with
  only the version, the release, the commit and the protocol), `keys.list`
  and `backup.target`, by a rule per command and peer on that socket; it
  makes no key
  ([`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md),
  point 4;
  [`a-mac-gets-its-backup-target-from-the-site-bundle`](a-mac-gets-its-backup-target-from-the-site-bundle.md),
  point 4). preserve's daemon calls no command there
  ([`preserve-asks-pledge-for-its-target-over-xpc`](preserve-asks-pledge-for-its-target-over-xpc.md)).
- **A front end is built only against socket protocols that meet these ten
  requirements:**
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

What falls with the point superseded: Atticus's front end as preserve's, and
as the source of pledge's frame; the condition that the logic in Atticus's
views moves into the daemons before a view is copied (no view is copied); the
concern about Atticus's updater (neither app has one).

## Consequences

- preserve's app has no description but the SPEC and the socket protocol. A
  thing a person would expect of a backup app that they do not carry is not
  in the app until the protocol carries it; deciding it is the protocol's
  work, not the app's.
- The web views that `crates/p-reserve/SPEC.md` ("The desktop app")
  recommended stay withdrawn for macOS, now because preserve's app shares the
  Swift code base with pledge's app, which is built; the Linux desktop stays
  open, and the web-view candidate stays the one that also serves a headless
  host.
- [`atticus-code-under-procession-licence`](atticus-code-under-procession-licence.md)
  stands for what pledge takes from Atticus's SSH half; no view and no frame
  is taken.
- A second front end for Linux remains to be written; the ten requirements
  keep it possible.
- One menu bar item and one install are given up; the second target can still
  present itself inside the first later.
