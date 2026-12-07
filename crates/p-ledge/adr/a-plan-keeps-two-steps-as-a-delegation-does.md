---
id: a-plan-keeps-two-steps-as-a-delegation-does
title: A confirmed approval of a request is one step, the touch being the yes; a delegation and a plan keep two steps
date: 2026-12-03
status: accepted
supersedes: confirmed-approval-in-one-step
---

# A confirmed approval of a request is one step, the touch being the yes; a delegation and a plan keep two steps

## Context

In the development form pledge asks in two steps: the dialog asks whether to
approve, then a second question stands in for the presence check. With a key
that enforces presence, the alternative is to raise the system's prompt together
with pledge's dialog. A click before the touch protects nothing, since a
program can send it, and two steps are two chances to stop being careful.
Against one step: a prompt that appears unasked trains a person to touch.

A plan ([`a-plan-is-exact-calls-approved-once`](../../../doc/adr/a-plan-is-exact-calls-approved-once.md);
not built) is approved by a signature of the confirmed approval key over the
plan's bytes. It is a grant ahead, like a delegation, and none of the cases the
accepted ADR decides. Its dialog can be long, and a prompt that stands over a
list the person has not read invites the touch. The prompt names counts only,
so the reading happens in the dialog. The operator decided on 2026-11-30 (B1 A)
that a plan is approved in two steps.

## Decision

Where the key enforces presence, a request in mode `ask` is one step: pledge's
dialog shows the request and the presence prompt is raised with it. The
person's answer to the prompt is the yes; there is no approve button before it.
Declining in the dialog, or cancelling the prompt, is the person's no. The
same holds for a signature with the shared key.

Issuing a delegation keeps two steps (operator, 2026-11-26): pledge's question
with the groups, the ceilings and the validity, then the delegation key's
presence check.

Approving a plan is two steps, the same way: pledge's dialog shows the plan
whole and asks whether to approve it; only when the person says yes does the
presence prompt come, for the signature of the confirmed approval key over the
plan. Declining in the dialog is the person's no, and cancelling the prompt is
too; both count as a decline of the plan. A click before the prompt releases
nothing either way, since the signature needs the touch.

Keys in files keep the two steps.

## Consequences

- Nothing a program can click for the person releases a signature; a program
  that sends clicks or keys can at most decline.
- The limits that bound a prompt that appears unasked apply unchanged: one
  dialog at a time, the queue limit, muting after three declines. A plan's
  prompt comes only after the person has said yes to its dialog, so it never
  appears unasked.
- A plan costs one click more than a request would. The steps of an approved
  plan are signed by a key that does not ask, so no step raises a prompt.
- Answers that end in no signature (admitting a program, ceilings, making or
  retiring a key) are not covered by this; they are
  [`presence-for-acts-without-a-signature`](presence-for-acts-without-a-signature.md).

## Corrections

- 2026-12-07: the first consequence says that "a program that sends clicks
  or keys can at most decline". Since the questions of a setup, of a
  delegation and about an unknown program are asked in pledge's window
  (operator, 2026-12-02; dialog protocol version 2), such a program can also
  press the window's buttons: go on to the key holder's prompt, admit a
  program once, which goes on to the signature's prompt, or block a program,
  which only narrows, as `programs.block` on `control.sock` already does
  ([`control-sock-client-holds-no-decision.md`](control-sock-client-holds-no-decision.md)).
  Nothing it clicks releases a signature: that part of the consequence
  stands. For the same reason the second consequence holds against the
  person's haste and not against such a program: a prompt that comes after a
  click a program sent was not asked for by the person, and the limits named
  there bound it. The decision is unchanged; its context already says that a
  click before the touch protects nothing.
