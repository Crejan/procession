---
id: record-is-a-chain-of-raw-lines
title: The record is one JSON-lines file, each entry hashing the raw bytes of the line before it, written before what it describes is sent
date: 2026-11-11
status: accepted
---

# The record is one JSON-lines file, each entry hashing the raw bytes of the line before it, written before what it describes is sent

## Context

pledge keeps a record of every signing request and every request
(`SPEC.md` section 6, R12 of `doc/approvals.md`). It must be readable by
`pledge history` and by the person's own tools without pledge running, show
removal or change in the middle, never miss an approval that was handed out,
and never become a way to reach the person's terminal with text from outside.

## Decision

- **One file of JSON lines**, appended to by `pledge serve` alone, under an
  exclusive lock; `pledge history` reads the file directly.
- **The chain is over raw bytes.** An entry's `prev` is the SHA-256 of the
  previous line exactly as it is in the file, without the newline. Nothing is
  re-serialised or canonicalised, on writing or on verifying: the principle of
  the signed formats (`doc/approval-formats.md`, section 1). A verifier reports
  every break and reads on, so one break does not hide the rest; an unfinished
  last line is cut off at start and the cut is recorded.
- **No record, no approval.** The entry is written and flushed before the
  approval or signature it describes is handed over; if it cannot be written,
  nothing is sent. A crash can lose a signature nobody received, never hand out
  one that is not recorded. Refusals and expiries are recorded the same way but
  release nothing.
- **The entry holds the fields, not a rendered text**, so a later change of
  wording does not change what the record says. Of data the SSH agent could
  not read the record holds only the hash and the length; of a request refused
  `not-showable` it holds the request's hash and none of the call's action,
  parameters or claim.
- **A delegation is named by the SHA-256 fingerprint of the agent's public
  key**, as `ssh-keygen -l` prints it.
- **Trimming re-hashes nothing.** Entries older than a year are removed from
  the start; the first entry kept keeps its `prev` to an entry that is gone and
  a `seq` above 1. The reader says from `seq` that earlier entries were
  removed, and a `trimmed` event after what is kept says how many and up to
  where. The first entry kept cannot say so itself: changing it would
  break the chain after it.

## Consequences

- The record shows a line removed or changed in the middle. It does not stand
  against whoever controls the person's account: the file can be rewritten from
  any point and hashed again, or cut at the end.
- `approved` in the record means that this machine signed, not that the action
  was done; what ran is in the service's log, joined by the call's identifier.
- A request answered again from the store (`doc/approval-connections.md`,
  section 3.7) is not recorded a second time.
- A hardware form could later anchor the newest hash in a signature by a key
  that needs no presence check; nothing does now.

## Corrections

- 2026-12-01: under Decision, "a `trimmed` event appended after the removal"
  became "a `trimmed` event after what is kept". The event is written into
  the new file, behind the entries kept, before that file takes the record's
  place, so that a crash between the two can no longer lose it. The decision
  is unchanged: trimming re-hashes nothing, and the event says what went. The
  owner agreed to the correction on 2026-12-01.
