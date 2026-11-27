---
id: dispatcher-rerates-within-the-approved-rating
title: The dispatcher rates a call again and refuses above the approved rating
date: 2026-11-11
status: accepted
---
# The dispatcher rates a call again and refuses above the approved rating

## Context

The service (`probe serve`, an unprivileged account) rates a call and has
the person approve that rating. The dispatcher (root, through sudo) opens
the file and runs the verb. `rate-by-parameter-rules-in-the-verb-table`
wants the file that was rated to be the file that is read, but sudo closes
every descriptor above 2, so the service cannot hand its open file over.
A link planted between the service's rating and the dispatcher's open would
then be read at a rating nobody approved. A root service would avoid the
hand-over and was rejected: it would put the whole service under root.

## Decision

- The service passes the approved rating to the dispatcher as
  `--within <exposure>,<damage>,<disruption>,<text|plain>`, read before the
  noun and nowhere else.
- The dispatcher opens the files itself, rates the call with the same
  `rate`, and refuses (exit 64, an audit line `refused` with
  `above-approved`, nothing run) when its rating is above `--within` on any
  scale. Order: the pure checks, the rating (where files are opened), then
  the lock, the start line and the verb.
- `--within` only restricts. A person at the dispatcher leaves it out and
  needs no approval; a call the table refuses is not made to run by it.
- The service passes `--call <uuid>` beside it, which joins the dispatcher's
  audit lines to the service's and to the person's record, and `--until
  <seconds>`, the call's deadline. With `--call` the dispatcher waits a
  bounded time for its lock, and after `--until` it does not start the verb;
  neither widens what a call may run.

## Consequences

- The service's account is allowed by sudo to run the dispatcher in the form
  `probe --within <rating> --call <uuid> --until <seconds> <noun> <verb> ...`
  and can through that rule run every verb the dispatcher admits; what holds
  it back is the service's own checks. Taking over that account is taking over
  the service, which the design trusts anyway.
- The sudo rule is written with sudoers wildcards, which pin only the shape
  of the prefix (`*` matches spaces too); the dispatcher parses every flag
  itself, each once, and refuses anything after them that starts with `-`.
  A tighter rule as a sudoers regular expression is possible and not used.
- A person's record can say `approved` for a call that did not run, because
  the dispatcher's rating was higher. The service's log and the
  dispatcher's audit line are what say so, under the call's identifier.
- The fourth token (`text` or `plain`) carries the approved `host_text`
  mark through the same flag; three tokens are refused, so an old caller
  fails clearly.
