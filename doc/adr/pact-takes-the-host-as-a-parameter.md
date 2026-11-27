---
id: pact-takes-the-host-as-a-parameter
title: pact offers one tool per service type and takes the host as a parameter of its own
date: 2026-11-27
status: proposed
supersedes: pact-passes-the-service-catalogue-through
---

# pact offers one tool per service type and takes the host as a parameter of its own

## Context

[pact-passes-the-service-catalogue-through](pact-passes-the-service-catalogue-through.md)
gave every service of a bundle tools of its own, named
`<name>__<host>__<tool>` when the bundle has several services. With one
service type on many hosts the model then reads the same definition once per
host: a task across 20 hosts loads 20 copies of every tool, and the names
differ only in the host. A long host name pushes a name over the 64 characters
a client accepts, and hosts such as `a.b` and `a-b` map to one prefix and stop
`pact` from starting. Which host a call is for is a choice of the call, not of
the tool.

## Decision

This ADR succeeds the name prefix of
pact-passes-the-service-catalogue-through only; everything else that ADR
decides stands as written there.

- `pact` offers one tool per service type (the bundle's `name`) and tool
  name: `<name>__<tool>` when the bundle has several types, the bare tool name
  when it has one. Neither part can hold `__`, so names cannot collide.
- `host` is `pact`'s own required member, like `wait_seconds`: a string whose
  `enum` lists the tool's hosts as the bundle writes them, also when there is
  one, so a schema keeps its shape when a host is added. A service schema that
  lists `host` is faulty.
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
