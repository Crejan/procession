---
id: tokens-never-administer-and-cached-groups-expire
title: A host or person token never administers, and cached groups count only within an age bound
date: 2026-11-19
status: accepted
---
# A host or person token never administers, and cached groups count only within an age bound

## Context

A host token names the login and groups of its calling user, and root on
the host can name any. A person token acts without a browser, so the
groups it acts with are those last asserted through the proxy, possibly
long ago. The person cache (SPEC 5.4) was meant never to be a source of
rights, yet a person token and a hand-over to someone absent both need
groups that the current request does not assert.

## Decision

- A host token is never an administrator, whatever groups the request
  names. It reserves for the login the request names and releases only
  where that login is the holder, on its own resource only; the named
  groups count for `reserve_groups` only.
- A person token never satisfies `admin_groups`. For `reserve_groups` and
  an action's `requires` it uses the cached groups if they were asserted
  at most `token_groups_max_age` ago (default 7 days); older, it acts as a
  person in no group.
- The cache is a source of rights in exactly two named cases, each with
  that age bound: a person token's groups, and the new holder's groups at
  a hand-over. A new holder whose groups are older or were never asserted
  is refused with a message that they must visit once.
- Only the proxy and the local socket assert groups into the cache.

## Consequences

- Stale authority never reaches administrator powers and expires for the
  rest. An administrator hands a reservation to an absent person by
  release and `adopt`, which does not look at `reserve_groups`.
- `place token list` shows "groups as of", so a person sees why a token
  stopped granting.
- A person who uses only a token must come through the proxy at least once
  per `token_groups_max_age`.
