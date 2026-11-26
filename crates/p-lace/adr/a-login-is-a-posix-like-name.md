---
id: a-login-is-a-posix-like-name
title: A login is a POSIX-like name, checked at every entrance
date: 2026-11-23
status: proposed
---
# A login is a POSIX-like name, checked at every entrance

## Context

A login reaches place from the identity provider through the proxy, from
an administrator through `adopt`, and from a host's root through a host
token. place accepted any text without whitespace, `, : /`, control or
bidirectional characters, so `x;reboot`, `$(id)` or `-x` was a login. The
`dcv` adapter (phase 3) passes the login to `ssh <manager>@<host> sudo -n
<claim_helper> --user <login>`, and ssh joins its arguments into one shell
command line on the far host.

## Decision

A login is a person's name, `[a-z_][a-z0-9_-]{0,31}`
(`a-persons-name-is-the-unix-login`, `p_ermit::text::is_login`). Every login
that enters place is checked against it (`validate::login`); group names keep
their own, wider rule.

## Consequences

- A login cannot break out of a shell command line or be read as an
  option before the adapter that uses it exists.
- A site whose logins hold other characters cannot use place until the
  rule is widened.
- A login cannot name the current or the parent directory when a later
  phase puts it in a path.
- Rows written before the rule may hold logins that do not fit. `place
  serve` names them once at start in its log, per kind of row, and
  changes none. Such a sharee can still be removed by name (removing
  access always works), but not be added again.
