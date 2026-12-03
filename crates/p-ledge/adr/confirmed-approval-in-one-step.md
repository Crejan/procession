---
id: confirmed-approval-in-one-step
title: A confirmed approval is one step; the dialog and the presence prompt come together, and the touch is the yes
date: 2026-11-18
status: superseded
superseded-by: a-plan-keeps-two-steps-as-a-delegation-does
---

# A confirmed approval is one step; the dialog and the presence prompt come together, and the touch is the yes

## Context

In the development form pledge asks in two steps: the dialog asks whether to
approve, then a second question stands in for the presence check. With a key
that enforces presence, the alternative is to raise the system's prompt together
with pledge's dialog. A click before the touch protects nothing, since a
program can send it, and two steps are two chances to stop being careful.
Against one step: a prompt that appears unasked trains a person to touch.

## Decision

Where the key enforces presence, a request in mode `ask` is one step: pledge's
dialog shows the request and the presence prompt is raised with it. The
person's answer to the prompt is the yes; there is no approve button before it.
Declining in the dialog, or cancelling the prompt, is the person's no. The
same holds for a signature with the shared key. Issuing a delegation keeps two
steps (operator, 2026-11-26): pledge's question with the groups, the ceilings
and the validity, then the delegation key's presence check.

Keys in files keep the two steps.

## Consequences

- Nothing a program can click for the person releases a signature; a program
  that sends clicks or keys can at most decline.
- The limits that bound a prompt that appears unasked apply unchanged: one
  dialog at a time, the queue limit, muting after three declines.
- Answers that end in no signature (admitting a program, ceilings, making or
  retiring a key) are not covered by this; they are
  [`presence-for-acts-without-a-signature`](presence-for-acts-without-a-signature.md).
