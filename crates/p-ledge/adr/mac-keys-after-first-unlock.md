---
id: mac-keys-after-first-unlock
title: Every key on a Mac is usable after first unlock, on this device only; a locked screen does not stop the keys that do not ask
date: 2026-11-20
status: accepted
---

# Every key on a Mac is usable after first unlock, on this device only; a locked screen does not stop the keys that do not ask

## Context

A Secure Enclave key's accessibility class is fixed when it is made. The
automatic approval key, the connection key and a bound key must sign with
nobody at the Mac: an agent works while its person does something else, pledge
holds its broker connection whenever the machine is awake, and a backup runs at
night. The owner decided on 2026-11-18 that a locked screen does not stop
automatic approvals. The hand checks of 2026-11-20 (10a, 10b) then showed that
on a Mac a key made "when unlocked" signs behind a locked screen just as one
made "after first unlock": the class does not follow the screen lock.

## Decision

Every key pledge makes on a Mac is "after first unlock, this device only". The
class "when unlocked" is not used.

## Consequences

- A key is never usable on another machine, and is expected to be unusable
  before the first login after a start.
- Behind a locked screen the keys that do not ask still sign for pledge, but
  only for requests that pass pledge's checks. A stolen, running Mac with a
  locked screen gives automatic approvals for agents already running until the
  delegation ends or an administrator blocks the person (`doc/approvals.md`,
  section 4, the row on a stolen machine).
- The asking keys cannot ask behind a locked screen; what pledge does then is
  [`mac-presence-check-per-signature-also-for-a-plan`](mac-presence-check-per-signature-also-for-a-plan.md).

## Corrections

- 2026-12-03: under Consequences, the reference for what pledge does when the
  asking keys cannot ask, `mac-presence-check-per-signature`, became
  `mac-presence-check-per-signature-also-for-a-plan`. The first is superseded by
  the second, which restates the rule for a locked screen. The decision is
  unchanged.
