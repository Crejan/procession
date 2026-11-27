---
id: signed-call-rides-in-the-mcp-tool-call
title: The signed call rides in the MCP tool call, and the service acts only on it
date: 2026-11-11
status: accepted
---
# The signed call rides in the MCP tool call, and the service acts only on it

## Context

An agent reaches a service of the approval system by MCP over HTTP, and
every call is signed in the sandbox by `pact`, never by the model
(`doc/approvals.md`, section 10). The signed bytes must reach the service
unchanged, beside a tool call that an MCP client and its model understand.

The first draft carried the call and its signature in HTTP headers. A call
can reach about 28 KiB once encoded, and many servers cap headers at
8 KiB. A session id would make the service keep state between requests,
and a body that repeats the action could be paired by a signer bug or an
attacker with a signed call for another action.

## Decision

- One endpoint, `POST /mcp`, MCP streamable HTTP, JSON-RPC 2.0. The service
  keeps no session: every tool call carries what decides it, and
  `initialize` is not needed first. The service never starts a message of
  its own, and a request with an `Origin` header is refused.
- The call and its signature are two members of `params._meta` of
  `tools/call`, `procession/call` and `procession/call_sig`, each the base64
  of the exact bytes, copied into the request without re-encoding. They are
  not HTTP headers.
- The service acts only on the signed call. The tool name, the arguments'
  `params` and `claim` must equal the call's action, parameters and claim;
  any difference is refused as invalid (exact code `mismatch`) and nobody is
  asked.
- `tools/list` is generated from the service's own table of actions; a
  listing and the core's view of an action come from one catalogue.
- A call's identifier is recorded when it is submitted, so the service
  itself refuses a repeated call.

## Consequences

- `_meta` is reserved by MCP (revision 2025-06-18) for metadata with free
  keys; `procession/` is not a reserved prefix. That revision's schema does
  not list `_meta` on `CallToolRequest.params`; the common SDKs accept it,
  and both ends here (`pact` and the service) are our own. A third-party
  client library that cannot set `_meta` cannot be a client; `pact` is the
  only client in a sandbox, so none is needed.
- The shared service layer of `p-act` (`p_act::service::mcp`) implements
  this for every service; p-robe and `player service` give it their tables;
  p-lace's MCP service, which is to do the same, is not built.
- Between agent and service the connection is plain in stage 1 (one
  machine). Across hosts it needs TLS; answers can be `secret`.
- The service does not verify the agent's certificate (pledge and the
  broker do), so a stranger gets as far as a signed request; the bound on
  waiting calls and signing nothing before the body check exist for that.
