---
id: a-plan-is-exact-calls-approved-once
title: A plan is exact calls approved once, each signed by the automatic key within the cap and the ask ceiling
date: 2026-12-03
status: accepted
---

# A plan is exact calls approved once, each signed by the automatic key within the cap and the ask ceiling

## Context

An agent that must change several hosts, or read twenty, asks the person once
per call. A fan-out then is a queue of dialogs, each over one call, and a person
who is asked twenty times stops reading. The delegation's ceilings do not help:
a call above the automatic ceiling is asked whatever came before. What the
person can judge in one sitting is a list of exact calls, read whole.

Not built. The operator decided on 2026-11-27 ("wie empfohlen", Q1 to Q6): the
host is a parameter of a call, and a bundle of actions is approved as a plan
that is stated ahead and reaches pledge through a service, as bytes. A plan
holds no step at the top of a scale. On 2026-11-30 the operator decided that a
plan is approved in two steps (B1 A), that the person's presence is bound to it
by a signature (B2 A), and that pact sends at most five calls of an agent at
once (B3 A).

## Decision

**What a plan is.** One line of JSON under the rules of
`doc/approval-formats.md` (signed bytes, unknown and repeated members refused):
an `id` (a UUID the agent made), `answer_by`, `until`, an optional `claim` of at
most 200 characters that is shown and never acted on, and steps. A step is one
exact call: service name, action and parameters under the call's own limits, a
`bound` (the highest rating at which it counts, never above `internal`,
`recoverable`, `brief`), `host_text`, and `hosts`: 1 to 64, none twice, exactly
one where the bound allows a change. Limits: 32 KiB (a service refuses a body
over 64 KiB and base64 adds a third), 24 steps of which at most 8 are changes
and 16 are reads, 256 calls over all hosts; one plan of an agent waits for an
answer and four approved ones may be open. `answer_by` is at most 10 minutes
ahead when first seen; `until` is later, at most 60 minutes ahead, and never
after the delegation's end. A plan that asks more is refused, not shortened.
These numbers are decided with this ADR.

**Who signs what.** The agent's key signs the plan in the namespace
`plan-v1@procession`. The person's confirmed approval key signs the plan's exact
bytes once, in `plan-approval-v1@procession`; pledge verifies that signature
itself, when it loads its store and before a step is used. For each step later
the person's automatic approval key signs an ordinary approval
(`approval-v1@procession`), and the service reads it as automatic. A service
verifies only `approval-v1@procession` and `clearance-v1@procession`, so a
plan's approval never verifies as the approval of a request. A call, a request,
an approval, a clearance, a certificate and a bundle do not change.

**How a call is matched to a step.** Only where the mode would be `ask`, after
every check made for a request today, pledge compares the call inside the
request with the step as UTF-8 bytes, without folding: equal service name, host
one of the step's `hosts`, equal action, equal parameters in number, order and
content. The call's `id`, `deadline` and `claim` are not compared. The request's
rating must be at or below the bound on every scale, and a request that says
`host_text` is not covered by a step that says none. A step is used once; the
use is written durably, with the hash of the request, before the key signs. The
same request bytes get the stored answer, so a repeat never reaches a second
step. Steps run in any order and subset. A request that no step covers is asked
as today. A step whose bound the service's rating exceeds is voided, recorded,
and the request goes to an ordinary dialog showing the real rating.

**Its way.** Over the broker only. The exchange on `service.sock` is frozen and
gets no message; the development form has no plans. pact signs the plan from a
tool of its own and sends it through a service, which carries it as bytes, makes
no decision and signs nothing. The broker checks what it checks for a call; the
plan reaches the pledge of the person whose delegation signed it, which checks
the plan again from its own state.

**What each part refuses.** pledge refuses a plan whose delegation is unknown,
withdrawn, blocked or ended; whose service or host is not the delegation's;
whose times are out of range (`plan-life`); whose `id` is used by other bytes
(`plan-used`); whose bound lies above the cap or above the ask ceiling
(`plan-bound`, `ceiling`); that is not showable, or from a muted agent, or over a
limit; and one whose presence check fails. A step at the top of a scale is
never covered. The new codes are verdicts, and outcomes for the agent:
`plan-bound` is `not-allowed`, `plan-life` and `plan-used` are `invalid`.

**What the one presence check covers.** One signature, by the confirmed
approval key over the plan's exact bytes. It is not the approval of any request
and no service sees it. It covers nothing at the top of a scale, nothing above
the ask ceiling, no service outside the delegation and no call that is not a
step. It is the one presence check of the plan; the steps are signed by a key
that does not ask. Its rules are those of
[`mac-presence-check-per-signature-also-for-a-plan`](../../crates/p-ledge/adr/mac-presence-check-per-signature-also-for-a-plan.md).

**What the person sees.** A dialog built from the plan's fields alone, nothing
shortened. Each change is shown alone and whole, a read as one block with every
host written out, each with the words "runs only if rated at most". Steps within
the automatic ceiling are listed apart. A plan that adds nothing is still shown,
because an answer without a dialog would tell an agent where its ceiling lies.

**The outcome of a plan.** An approved plan is `done` for the agent. Where
[`agent-learns-a-coarse-outcome`](agent-learns-a-coarse-outcome.md) says
`isError` is true "for everything but a verb that ran and exited 0", this ADR
reads the sentence so: `isError` is false for `done` of an approved plan, which
is no verb, and true for every other outcome. That ADR is not changed.

**Ending.** The person ends a plan with a command of pledge, at once and with no
presence check, since it only restricts. A withdrawal or the end of the
delegation ends its plans; a blocked approving key makes the plan unused; a plan
ends at `until`. A step whose call failed after pledge signed is spent.

## Consequences

- A misled agent gains several changes under one presence check, and it may run
  the steps in any order, any subset, and after a failed step. It is bounded by
  at most 8 changes each shown alone, nothing at the top of a scale or above the
  ask ceiling, each step once, at most 60 minutes, and one waiting plan per
  agent, where a declined plan counts toward muting. A person who approves a plan
  unread is not stopped, as for a request.
- A copy of the agent's key can use up the steps of an approved plan before the
  agent does. It gets what the person approved, once.
- The service that carries a plan reads all of it, also steps and parameters
  meant for other hosts; today it sees only its own calls. This follows from the
  decision that a plan reaches pledge through a service. A taken-over service
  cannot alter or make a plan, and a false `done` leads only to calls that are
  asked as today.
- Malware in the person's session gains nothing with keys in files, which it
  already signs with. pledge verifies every stored plan's approval when it
  loads its store, so a plan written into the store needs the confirmed key.
- The record has an entry kind for a plan and events for its end and a voided
  step; no record, no plan. A plan that is not showable is recorded by its hash
  only. Whether new kinds fit a record frozen with stage 1 rests on the practice
  of adding members and kinds that `pledge history` prints by their head; the
  operator has not confirmed it.
- Open: an order among the steps of a plan is not decided; nothing here stops a
  model from running change 2 after change 1 failed, and the person can end the plan.
- Successors of ADRs that a plan makes false:
  [`mac-presence-check-per-signature-also-for-a-plan`](../../crates/p-ledge/adr/mac-presence-check-per-signature-also-for-a-plan.md),
  [`a-plan-keeps-two-steps-as-a-delegation-does`](../../crates/p-ledge/adr/a-plan-keeps-two-steps-as-a-delegation-does.md),
  [`presence-prompt-names-what-is-asked-and-never-cuts`](presence-prompt-names-what-is-asked-and-never-cuts.md),
  [`pact-signs-calls-and-plans-in-process`](../../crates/p-act/adr/pact-signs-calls-and-plans-in-process.md), [`pact-offers-a-plan-tool-of-its-own`](pact-offers-a-plan-tool-of-its-own.md).

## Corrections

- 2026-12-03: under Decision, "These numbers are proposed with this ADR" became
  "These numbers are decided with this ADR". The operator accepted the ADR with
  these numbers on 2026-12-03. The decision is unchanged.
- 2026-12-03: under Consequences, "Successors of accepted ADRs that a plan makes
  false, as drafts" became "Successors of ADRs that a plan makes false". The
  operator accepted the five successors on 2026-12-03, and the ADRs they succeed
  are superseded. The decision is unchanged.
