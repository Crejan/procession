# p-lace: proposed changes to SPEC.md

SPEC.md is the owner's, so none of this is edited there. Part A is what the owner decided (relayed by the team-lead,
and built); part B is text the SPEC lacks and a convention (README) or the code needs, for him to decide. Each entry:
section, old sentence, new sentence, reason.

## A. Decided

### A1. 5.3, the `host:<resource>` row (decision 1)

- **Old:** "read the notice and `busy` of that one resource; reserve and release **that resource only, only for the
  login the request names**, with the groups the request names (8.4)"
- **New:** "read the notice and `busy` of that one resource; reserve for the login the request names and release only
  where the holder is that login, on **that resource only**. It never has an administrator's rights; the groups the
  request names count for `reserve_groups` only (8.4)"
- **Reason:** the host surface is never an administrator, whatever groups the request names. Built: `Credential::Host`.

### A2. 5.3, the `person` row, and 12 (decision 2)

- **Old:** "the API as that person, with the groups they had when they last came through the proxy (refreshed on each
  visit); never the token, import and resource-administration routes"
- **New:** "the API as that person, never an administrator: a person token never satisfies `admin_groups` (no release
  of another's, no adopt, no administrator's edits), and never the token, import and resource-administration routes.
  For `reserve_groups` and an action's `requires` it uses the groups last asserted through the proxy if that
  assertion is at most `token_groups_max_age` old (default 7 days); older, it acts as a person in no group until the
  person next comes through the proxy. `place token list` shows "groups as of"."
- **12, `[server]`:** add `token_groups_max_age = "7d"`.
- **Reason:** stale authority must not reach administrator powers, and must expire. Built: `Credential::PersonToken`,
  `token::person_actor`, `token::view`, `Config.server.token_groups_max_age`.
- **Detail built, to confirm:** "asserted through the proxy" counts the proxy (`Web`) and the local socket (`Cli`,
  NSS groups). An assertion by a host, by an agent's delegation or by an adoption does not refresh the cache.

### A3. 5.4 (decision 3)

- **Old:** "It is a cache for display and for picking sharees, never a source of rights: rights come from the current
  request's identity."
- **New:** "It is a cache for display and for picking sharees, never a source of rights: rights come from the current
  request's identity. Two named exceptions, each with an age bound (`token_groups_max_age`): the groups a person
  token acts with (5.3), and the groups checked for the new holder of a hand-over (3.3). A new holder whose groups
  are older, or were never asserted through the proxy, is refused with a message that they must visit once."
- **3.3, hand over:** add "the administrator's path for such a person is to release and `adopt` (adopt does not look
  at `reserve_groups`)".
- **Reason:** as decided. Built: `Person.groups_at`, `Person::fresh_groups`, `Core::hand_over`.

### A4. 6, the MCP layer (decision 4)

- **Old:** "The MCP layer is `rmcp` (server, streamable HTTP transport in stateless mode, no session id), with the
  `_meta` members read from the request context."
- **New:** "The MCP layer is the shared listener and service core of the approval system (`p_act`, features `service`
  and `service-http`, moved out of p-robe): the same limits, the same reading of `_meta`, the same result shape. place
  supplies one implementation of the trait `Actions`: the service name `place`, the catalogue with schema, rating
  rule and outside-text mark, `find`, `rate`, the argument class and `perform`."
- **Reason:** one service core for both services; no `rmcp`. Not built (waits for the move). 14, the MCP line:
  "tools generated from `describe`" stays; "the shared service side is p-act's to test" stays.

### A5. 6.1, outside text (decision 5)

- **New paragraph after the core tools table:** "Every tool that returns text other people wrote (a purpose, a note,
  a display name: `place_list`, `place_who` and any other) carries the outside-text mark (`procession/host_text` in
  `_meta`, the signed `host_text` in the request) and its text goes through the same escaping. The mark's name stays
  `host_text`; its meaning is 'text the service did not write'."
- **Reason:** as decided. Not built (MCP).

## B. Proposed, not yet decided

### B1. Exit codes (README: a status verb documents them in a table)

Add to 8.3 / 11.3 (the code in `host.rs` has these constants):

| Verb | 0 | 1 | 2 | 3 | 4 |
|---|---|---|---|---|---|
| `place busy`, `place host busy` | free | (refused: the server said no) | usage | reserved | unknown (no copy, or stale; `--fail-open` turns it into 0 with the reason on stderr) |
| `place host gate` | login may go on | login refused (reason printed) | usage | - | - |
| `place host notice` | printed or nothing to print | - | usage | - | - |

`place busy` with several resources (`--label`): proposed, the highest of the codes found (4 over 3 over 0); SPEC says
nothing.

### B2. 3.1 and 8.1, the `notice` capability's settings

`mode`: `warn` (default) or `enforce`; `exempt_groups`: list of group names; unknown keys refused. Built in
`validate::notice_settings`, checked at create and import. (The SPEC's example has only `mode`.)

### B3. 8.2, what a stale copy says

"After `stale_after` the notice reads 'state of the reservation unknown since ...'": built to print that only when
the copy then named a holder and the login is not allowed; a stale copy of a free resource prints nothing. Reason: a
server outage should not put a warning on every login of every free host.

### B4. 11.1, error codes

Add `unknown-reservation` and `unknown-person` to the closed list (the first for a missing or already ended
reservation, the second for a sharee or new holder never seen).

### B5. 12, keys without a place

`adapter_retries` (5), `adapter_parallel` (8) and `status_cache` (15s) are named in 7.3 but absent from the file
description; built in `[server]`. Durations are written `<digits>` and one of `s`, `m`, `h`, `d` (no `1.5h`, no
`1h30m`).

### B6. 5.1, repeated and malformed identity headers

A repeated login, groups, name or mail header, or a value with a control character or bidirectional mark, is refused
with 400 like an identity header from an untrusted peer; an empty login header from a trusted peer is "no identity"
(401). Built in `identity::ProxyTrust::identify`.

### B7. 5.2, a group lookup that fails

- **Old:** "the login is its passwd name, the groups `nix::unistd::getgrouplist`" (and `nix` is no longer used:
  `p_ermit::peer::account_groups`).
- **New (added):** "If the groups of the calling account cannot be read (the account database or the directory
  service does not answer), the request is refused as unavailable to decide, with a message saying so; it is never
  answered as if the person were in no group. A group whose name the register cannot carry (see the group charset) is
  left out."
- **Reason:** an empty list would silently remove what the person's groups allow, and be indistinguishable from "no
  groups". Built: `SocketError::GroupsUnavailable`. The listener (not built) answers it with HTTP 503 or, on the
  command line, exit 1 with the message; that status mapping is for the owner to confirm.
