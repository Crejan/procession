---
id: agent-entrance-only-from-stage-3
title: place's agent entrance is built on the broker form, opens only from stage 3, and takes identity only from the signed call
date: 2026-11-19
status: accepted
---
# place's agent entrance is built on the broker form, opens only from stage 3, and takes identity only from the signed call

## Context

place grants by groups (`reserve_groups`, `admin_groups`). An agent's
groups are those of its delegation; under the local approver and in
stage 2 they are what the person's own pledge wrote, verified by nobody
(`a-service-rates-with-the-caller-and-again-before-perform`). The local
approver serves one person, while place serves a whole site. A service's MCP
listener without TLS is allowed on loopback only, and place's server is one
per site while agents run on persons' machines.

## Decision

- The agent entrance is built on the approver for many persons (the
  broker form), not on the local approver, and is switched on only at a
  site at stage 3, where the broker refuses a delegation that names a
  group the person is not in.
- `rate` refuses the release of another's reservation by a
  non-administrator with `NotAllowed`, before anybody is asked; `perform`
  checks the groups again in place's own transaction.
- `mcp_listen` is empty or a loopback address with a port. Agents reach it
  through the TLS-ending proxy that people already need, which forwards
  one path and adds nothing place reads.
- The agent entrance takes identity only from the signed call, never from
  a header; `trusted_proxies` does not apply to it.
- place's settings repeat the shared service members and the broker
  form's, not the local approver's.

## Consequences

- Phase 4 is not built; it rests on p-act's broker form, which exists, and waits
  for a site at stage 3. Tests may construct the service by hand.
- How place learns that the site is at stage 3 is not decided.
- One proxy serves people and agents; the entrances stay apart because
  each takes identity in its own way.
