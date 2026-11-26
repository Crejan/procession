---
id: agent-learns-a-coarse-outcome
title: An agent learns a coarse closed outcome and no progress of its request
date: 2026-11-11
status: proposed
---
# An agent learns a coarse closed outcome and no progress of its request

## Context

pledge and the broker give a service exact reasons for a "no": a ceiling,
a withdrawn delegation, a limit, a mute. An agent is not trusted, and exact
reasons would tell it where ceilings, limits and delegations lie
(`doc/approvals.md`, section 10). Its model still needs to know what to do
next: repeat, change the plan, fix the call, or find out what the host did.

A call can wait minutes for a person. A client that reads silence as a dead
connection gives up, and a notice such as "your person was asked" or
"approved, running" would tell the agent about the person's machine.

## Decision

- The first text content of a tool result is one outcome object from a
  closed list: `done`, `declined` (no reason), `expired`, `refused` with one
  of `not-allowed`, `invalid` or `try-later`, `unavailable` (certainly
  nothing was started) and `failed` (started, no result). `isError` is true
  for everything but a verb that ran and exited 0.
- `p_act::service::outcome` maps each exact code of pledge and of the broker
  to that list, with a test per code; the service's own codes get their
  outcome in the core, where they arise. An unknown code maps
  to `not-allowed`. A received string is never copied into what an agent
  reads. The exact code, with who said it, goes to the service's own log
  line under the call's identifier.
- With a `progressToken`, the response is a stream whose head is sent as
  soon as the service accepts the call, followed by keepalive comments while
  the person is asked and while the verb runs, and the JSON-RPC response
  last. There is no notice of a request's progress: the service sends no
  `notifications/progress`. A call refused before acceptance, or one
  without a token, is answered once as plain JSON.
- A cancelled or dropped call is not run: the service closes its
  connection to pledge or the broker, keeps the identifier as used, and
  runs nothing even if an approval arrives later.

## Consequences

- The person reading an agent's report sees only the coarse class; the
  exact reason is in the service's log and in pledge's record. Whether an
  agent may ask for it is not decided.
- `unavailable` and `expired` tell an agent that asking again is safe;
  `failed` tells it to find out what the host did before anything that
  changes something.
- The outcome for a lost answer (a call sent, whether it ran not known) is
  made by `pact` alone (`doc/approvals.md`, section 10).
- A broker that is not ready (`not-ready`) is `unavailable`, and the service
  does not resubmit the same request in a loop.
