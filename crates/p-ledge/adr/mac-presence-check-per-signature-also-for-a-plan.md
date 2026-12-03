---
id: mac-presence-check-per-signature-also-for-a-plan
title: One fresh presence context per signature, a plan's signature included, ended by pledge at its own deadline, with every ending read from one table
date: 2026-12-03
status: accepted
supersedes: mac-presence-check-per-signature
---

# One fresh presence context per signature, a plan's signature included, ended by pledge at its own deadline, with every ending read from one table

## Context

A confirmed approval needs one presence check per signature, enforced by the
key, not by pledge's code (`doc/approvals.md`, section 1 and flow B). On a Mac
a key with user presence takes an authentication context when it is loaded, and
the system raises its prompt when the key signs. The owner's hand checks showed
how that behaves: a context that is kept signs a second time with no touch,
although its reuse time is zero (4b); the prompt has no end of its own within
13.5 minutes (2b); the program can close it by invalidating the context, and
that ending has a code of its own (-9, 2c); the person's cancel is -2 (2a);
three wrong fingers end it with -1 (2d); behind a locked screen it fails at
once with -4 and no prompt (10c); a key bound to the current fingers, after a
finger was added, fails with an error of another domain (`CryptoTokenKit` -3,
15).

A plan ([`a-plan-is-exact-calls-approved-once`](../../../doc/adr/a-plan-is-exact-calls-approved-once.md);
not built) adds one signature that asks: the confirmed approval key over the
plan's exact bytes, once. The accepted ADR this one replaces lists four cases
of presence signatures with a deadline and names "request" and "the same
bytes"; a plan is none of them. The operator decided on 2026-11-30 (B2 A) that
the plan's presence is bound by this signature and that this successor restates
every rule and adds the plan. Every rule below that does not name a plan is the
accepted ADR's, unchanged.

## Decision

- **The key holder never keeps and never reuses a context.** For each
  signature with an asking key, a plan's included, it makes a fresh context
  inside the call, loads the key with it, signs once, and invalidates it before
  returning, on every path. No field, global or cache holds a context or a key
  loaded with one. The steps of an approved plan are signed by the automatic
  approval key, which does not ask, so no context is made, kept or reused for
  them.
- **Every presence signature has pledge's own deadline**, and pledge ends the
  prompt at it by invalidating the context: the call's deadline for an
  approval; the plan's `answer_by` for the approval of a plan; 60 seconds for a
  login on the SSH agent socket, for issuing a delegation and for retiring a
  key.
- **A locked screen is never a refusal.** A request or a plan that needs a
  presence check while none can be made is not answered; it waits like a queued
  request, pledge asks again when the screen unlocks and at the latest every 5
  seconds, and at its deadline it is `expired`. The record says why it could
  not be asked. The steps of an approved plan are signed meanwhile, as every
  automatic approval is.
- **An ending is read by error domain and code together, from one table in the
  key holder.** Cancel at the prompt is the person's no (`declined`), for a
  plan as for a request. The holder's own invalidation is `expired` or
  `cancelled`, as the reader asked for it; a -9 the holder did not cause is a
  failure.
- **Wrong fingers are not a decline**: dialog and prompt are raised once more;
  pledge's dialog says that the finger was not recognised, and the system's
  prompt keeps its words; a second failure is `refused`,
  reason `presence-failed`, a passing condition (not stored, the same bytes of
  a request or a plan may come again, not counted toward muting). A pair of
  domain and code that the table does not know is the same `presence-failed`,
  logged with both, never guessed.
- A key the hardware no longer signs with is shown as ended in `pledge keys`,
  not reported as a failed request each time.
- **A plan's approval is only a signature over the plan's bytes** in the
  namespace `plan-approval-v1@procession`. It is not the approval of any
  request, no service sees it, and the check covers nothing beyond the plan as
  signed. Ending a plan only restricts and needs no presence check.

## Consequences

- A holder that kept a context "for the session" would turn one check per
  signature into one per start, with nothing on screen or in the record to show
  it; the rule is tested, not left to habit.
- `presence-failed` is a reason in pledge's list and one of the exchange's
  passing conditions (`doc/approval-connections.md`, section 3.7); p-act and
  pledge know it. With keys in files nothing produces it.
- A sensor fault or an unknown code never mutes an agent: only the person's
  cancel counts as a decline, of a plan too.
- One presence check per plan, not per step: the person reads the plan in
  pledge's dialog and the prompt follows
  (`a-plan-keeps-two-steps-as-a-delegation-does`).
- Without the signature a plan written into pledge's store could not be told
  from an approved one. pledge verifies it when it loads the store and before a
  step is used, so forging a plan needs the confirmed key.
