---
id: a-group-lookup-that-fails-refuses-the-request
title: A group lookup that fails refuses the request, and a group the register cannot carry is left out
date: 2026-11-19
status: accepted
---
# A group lookup that fails refuses the request, and a group the register cannot carry is left out

## Context

On the local socket and in a host's `claim`, place reads the caller's
groups from the account database, which may be a directory service that
does not answer. An empty list would silently remove what the person's
groups allow and look like "no groups". Identity providers also send group
names the register cannot carry (a space, a path such as `/lab/ws-users`);
on the proxy path such a group made the whole request fail with 400, so
that person could not use place at all.

## Decision

- If the caller's groups cannot be read, the request is refused as
  unavailable to decide, with a message saying so. It is never answered as
  if the person were in no group.
- A group whose name the register cannot carry is left out on the socket and
  on the proxy path. The host commands send the caller's groups as the account
  database gives them, and the server refuses a request that names such a
  group.

## Consequences

- A directory outage stops place's local and host commands instead of
  quietly narrowing rights.
- No `reserve_groups` or `admin_groups` can name a group that is left out,
  so leaving it out takes nothing away.
- How the listener and the command line show "unavailable to decide"
  (503, exit 1) is part of the SPEC's error table.
