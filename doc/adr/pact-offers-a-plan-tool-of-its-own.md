---
id: pact-offers-a-plan-tool-of-its-own
title: pact passes a service's tool text and schema through, bounded, one tool per service type, takes the host as a parameter, and offers one tool of its own, the plan
date: 2026-12-03
status: accepted
supersedes: pact-takes-the-host-as-a-parameter
---

# pact passes a service's tool text and schema through, bounded, one tool per service type, takes the host as a parameter, and offers one tool of its own, the plan

## Context

`pact` offers the model the tools its services list. A tool's name,
description and input schema are text a service writes into a model's context,
which is a prompt injection channel. The first version of `pact` put a schema of
its own in front; the p-robe review showed what that loses: `maxItems: 0` for a
verb without arguments, the argument pattern, the lengths, so the model learns
them only from refusals. A model must also learn that a tool's result holds
text others wrote on the host, without trusting a service's own wording for it.
[pact-passes-the-service-catalogue-through](pact-passes-the-service-catalogue-through.md)
decided this, and it holds.

That ADR gave every service of a bundle tools of its own, named
`<name>__<host>__<tool>`. [pact-takes-the-host-as-a-parameter](pact-takes-the-host-as-a-parameter.md)
replaced the prefix: with one service type on many hosts the model read the
same definition once per host, a long host name pushed a name over the 64
characters a client accepts, and `a.b` and `a-b` collided. Which host a call is
for is a choice of the call, not of the tool. That decision holds.

A plan ([`a-plan-is-exact-calls-approved-once`](a-plan-is-exact-calls-approved-once.md);
not built) is stated by the agent ahead and signed by pact, so pact needs a
tool no service lists. The accepted ADR says `pact` adds only bounds, `host`,
`wait_seconds` and the grouping and naming, and that a tool call is one call
for one host; with a plan tool both sentences are false. The operator decided
on 2026-11-27 ("wie empfohlen", Q2 and Q3) that the host is a parameter and that
a bundle of actions is approved as a plan.

This ADR is a full successor: it restates every decision of
pact-takes-the-host-as-a-parameter that still holds and adds the plan tool,
because once this ADR is accepted the old one is marked superseded as a whole.

## Decision

- The service's `title` and `description` pass through after a check, never
  repaired and never cut. From its `inputSchema` `pact` rebuilds the parts it
  knows (`params`, `claim`), and a keyword it does not know there is left out;
  of `annotations` only MCP's four boolean hints pass. A tool that breaks a
  rule (length, one line, the character rule, a property other than `params`
  and `claim`, other properties allowed, an unknown member of a position,
  `$ref`, `$defs`, `default`, `examples`, `oneOf`, `anyOf`, `allOf`, `not`,
  `if`) is dropped with a log line.
- `pact` adds only: bounds are never widened beyond the formats' limits;
  `wait_seconds` and `host` are `pact`'s alone (a service schema that lists
  either is faulty); the grouping and naming below; and the tool `plan`, below.
- `pattern` is passed on as data and not evaluated by `pact`; the numeric
  bounds are enforced before signing.
- Every tool carries the boolean `_meta` member `procession/host_text`. For a
  tool marked `true`, `pact` appends one fixed sentence of its own, the same for
  every service; a service description that already holds it is dropped.
- A verb answer that a service gives as structured data reaches the model only
  as structured data, every string escaped, never flattened into text; an
  answer without it is read in the older text shape, each text escaped as a
  whole.
- `pact` offers one tool per service type (the bundle's `name`) and tool
  name: `<name>__<tool>` when the bundle has several types, the bare tool name
  when it has one. Neither part can hold `__`, so names cannot collide. The
  service always receives its own tool name.
- `host` is a required member: a string whose `enum` lists the tool's hosts as
  the bundle writes them, also when there is one, so a schema keeps its shape
  when a host is added.
- The definitions of one tool must agree across its hosts, the tool's listed
  rating (`procession/rating`) included, which pact reads. The one most hosts
  give is offered, a tie going by the bundle's order; a host whose definition
  differs in anything is left out of that tool, with a log line. A tool with no
  rating is offered and cannot be a step of a plan.
- One tool call is one call for one host. `pact` takes the bundle's entry of
  the tool's type whose host equals `host` byte for byte; the call's service
  is that entry's host and name, and the request goes to that entry's URL. The
  model's string selects the entry and goes into neither. A host that is not
  one of the tool's is the model's mistake: an MCP error, nothing signed.
  `host` is not sent to the service.
- **The tool `plan` is `pact`'s own.** It takes `steps`, each with `tool`,
  `host` and `params` and an optional `bound`, an optional `claim`, an optional
  `valid_seconds` (900 by default, 3600 at most) and `wait_seconds`. A
  service's tool of that name is dropped with a log line. pact checks every
  step as it checks a tool call (the tool exists, the host is one of the tool's,
  the bounds of `params`); the step's bound is the tool's listed rating or a
  lower one the model states, never above `internal`, `recoverable`, `brief`, so
  a tool rated at the top needs a lower stated bound or stays out of the plan.
  An error is an MCP error in plain words and nothing is signed. pact groups
  equal reads into one step with several hosts, sets `until` no later than its
  certificate's end, signs the plan in `plan-v1@procession`, sends it through
  the service of the first step, and takes one of the waiting places. The plan
  is no tool call for one host and is no call; the calls it covers are made
  later with the ordinary tools, each once. pact keeps nothing of a plan.
  `INSTRUCTIONS` gains three sentences: what a plan is for, that its calls are
  then made with the ordinary tools, each once, and that plain reads need none.
- `pact` sends at most five calls of an agent at once and holds the rest
  unsigned (operator, 2026-11-30, B3 A).

## Consequences

- Services (p-robe, and any later one) write their listings to these rules:
  one line, the rating first, the `host_text` mark on every tool, no
  `wait_seconds`, no `host`, and no tool named `plan`. The instances of one
  service type list the same definitions, or a differing host loses the tools
  that differ.
- What a position name, a length or a pattern says is a description for the
  model, not a check anyone may rely on: the service enforces its arguments
  itself.
- The model is told about host text in `pact`'s words, not a service's.
- The tool list grows with the service types and their tools, not with the
  hosts, and by one tool, `plan`. No name holds a host, so hosts no longer push
  a name over 64 characters or make two names collide.
- The enum costs about 25 bytes per host per tool, read where the model reads
  the tool. At a few hundred hosts per type a free string that `pact` checks
  may be cheaper; that is a later decision.
- In a rolling upgrade a host whose listing differs loses the changed tools
  until it is upgraded; the model never reads a description that does not fit
  the host it calls.
- Nothing signed changes for a call. Each call still names one host and one
  service; the service still refuses a call that does not name its own, and
  pledge still refuses a signer that is not the service of the host the call
  names. A plan is one more signed document, and pledge checks it.
- A task over several hosts is one tool call per host, which a client may run
  in parallel, five at a time; or one plan, then one tool call per host.
- A service that carries a plan reads all of it, which a service otherwise
  never does.

## Corrections

- 2026-12-03: under Decision, "`valid_seconds` (proposed: 900 by default, 3600
  at most)" became "`valid_seconds` (900 by default, 3600 at most)". The operator
  accepted the ADR with these numbers on 2026-12-03. The decision is unchanged.
