---
id: a-service-rates-with-the-caller-and-again-before-perform
title: A service's rules see the caller, refuse by class, and are applied again before perform
date: 2026-11-19
status: accepted
---
# A service's rules see the caller, refuse by class, and are applied again before perform

## Context

The shared service layer (`p_act::service`) was cut for p-robe, whose
verbs do not depend on who calls. p-lace, the second service, grants by
person and group: releasing someone else's reservation depends on whether
the named holder is the caller and whether the caller administers the
resource. Its tools take different parameters (a resource id, free text, a
time), and a rating that depends on an adapter's `in_use` can change in
the minutes a person takes to approve. The trait gave `rate` and `perform`
neither the person nor the groups, could refuse only as `invalid`, judged
arguments without knowing the action, and compared actions, not the tool
names a model sees.

## Decision

- The core hands every service a `Caller { person, groups }`, read from
  the agent's certificate, at `rate` and at `perform`. At `rate` both are a
  claim; at `perform` the person is verified. The groups are true
  membership only under a verified clearance of stage 3; before that a
  service grants nothing by them.
- `rate` refuses with a class: `Rejected::Invalid`, `NotAllowed` or
  `TryLater`. It runs for a caller nobody has verified, so a refusal may
  reveal only what the service rates `open`.
- `arguments_ok` receives the action as well as the parameters.
- `rate` waits on nothing outside the process: no subprocess, no network,
  no adapter. What it does not know it rates at the tool's worst case.
- The core rates the call again immediately before `perform`, with the
  same caller, and performs nothing if the rating rose above the approved
  one (`Rating::within`) or the rule now refuses.
- `check_catalogue` refuses two tools with one action or one tool name; a
  tool name is the action's words joined by `_`, and a `-` stays.
- The catalogue is fixed when the service starts.

## Consequences

- p-lace can rate `place_release` by holder and administrator, and refuse
  a release of another's before anybody is asked.
- A service that grants by groups cannot open its agent entrance before
  stage 3 (`agent-entrance-only-from-stage-3`).
- A call can be approved and still not run, because the rating rose; the
  service's log line under the call's identifier says so.
- A service whose tools change at run time (p-lace's adapters on SIGHUP)
  offers the new tools only after a restart.
- A tool may describe its parameters by position (`ToolSpec::positions`,
  listed as `prefixItems` with a `title` for each); that is description only,
  and a service enforces its arguments itself.
