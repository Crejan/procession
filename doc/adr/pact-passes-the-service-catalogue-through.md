---
id: pact-passes-the-service-catalogue-through
title: pact passes a service's tool text and schema through, bounded, and adds only its own few parts
date: 2026-11-18
status: superseded
superseded-by: pact-takes-the-host-as-a-parameter
---

# pact passes a service's tool text and schema through, bounded, and adds only its own few parts

## Context

`pact` offers the model the tools its services list. A tool's name,
description and input schema are text a service writes into a model's context,
which is a prompt injection channel. The first version of `pact` put a schema of
its own in front; the p-robe review showed what that loses: `maxItems: 0` for a
verb without arguments, the argument pattern, the lengths, so the model learns
them only from refusals. The review's alternative was to take exactly three
keywords from the service. A further question was how a model learns that a
tool's result holds text others wrote on the host, without trusting a service's
own wording for it.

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
  `wait_seconds` is `pact`'s alone (a service schema that lists it is faulty);
  a name prefix `<name>__<host>__` only when the bundle has several services.
- `pattern` is passed on as data and not evaluated by `pact`; the numeric
  bounds are enforced before signing.
- Every tool carries the boolean `_meta` member `procession/host_text`. For a
  tool marked `true`, `pact` appends one fixed sentence of its own, the same for
  every service; a service description that already holds it is dropped.
- A verb answer that a service gives as structured data reaches the model only
  as structured data, every string escaped, never flattened into text; an
  answer without it is read in the older text shape, each text escaped as a
  whole.

## Consequences

- Services (p-robe, and any later one) write their listings to
  these rules: one line, the rating first, the `host_text` mark on every tool,
  no `wait_seconds`.
- What a position name, a length or a pattern says is a description for the
  model, not a check anyone may rely on: the service enforces its arguments
  itself.
- The model is told about host text in `pact`'s words, not a service's.
