---
id: pact-takes-the-host-as-a-parameter
title: pact passes a service's tool text and schema through, bounded, one tool per service type, and takes the host as a parameter of its own
date: 2026-11-27
status: superseded
superseded-by: pact-offers-a-plan-tool-of-its-own
supersedes: pact-passes-the-service-catalogue-through
---

# pact passes a service's tool text and schema through, bounded, one tool per service type, and takes the host as a parameter of its own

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

That ADR also gave every service of a bundle tools of its own, named
`<name>__<host>__<tool>` when the bundle has several services. With one service
type on many hosts the model then reads the same definition once per host: a
task across 20 hosts loads 20 copies of every tool, and the names differ only
in the host. A long host name pushes a name over the 64 characters a client
accepts, and hosts such as `a.b` and `a-b` map to one prefix and stop `pact`
from starting. Which host a call is for is a choice of the call, not of the
tool.

This ADR is a full successor: it restates every decision of
pact-passes-the-service-catalogue-through that still holds and replaces only
the name prefix, because once this ADR is accepted the old one is marked
superseded as a whole.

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
  either is faulty); the grouping and naming below.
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
- The definitions of one tool must agree across its hosts. The one most hosts
  give is offered, a tie going by the bundle's order; a host whose definition
  differs in anything is left out of that tool, with a log line.
- One tool call is one call for one host. `pact` takes the bundle's entry of
  the tool's type whose host equals `host` byte for byte; the call's service
  is that entry's host and name, and the request goes to that entry's URL. The
  model's string selects the entry and goes into neither. A host that is not
  one of the tool's is the model's mistake: an MCP error, nothing signed.
  `host` is not sent to the service.

## Consequences

- Services (p-robe, and any later one) write their listings to these rules:
  one line, the rating first, the `host_text` mark on every tool, no
  `wait_seconds` and no `host`. The instances of one service type list the
  same definitions, or a differing host loses the tools that differ.
- What a position name, a length or a pattern says is a description for the
  model, not a check anyone may rely on: the service enforces its arguments
  itself.
- The model is told about host text in `pact`'s words, not a service's.
- The tool list grows with the service types and their tools, not with the
  hosts. No name holds a host, so hosts no longer push a name over 64
  characters or make two names collide.
- The enum costs about 25 bytes per host per tool, read where the model reads
  the tool. At a few hundred hosts per type a free string that `pact` checks
  may be cheaper; that is a later decision.
- In a rolling upgrade a host whose listing differs loses the changed tools
  until it is upgraded; the model never reads a description that does not fit
  the host it calls.
- Nothing signed changes. Each call still names one host and one service; the
  service still refuses a call that does not name its own, and pledge still
  refuses a signer that is not the service of the host the call names.
- A task over several hosts is one tool call per host, which a client may run
  in parallel.
