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
| `place busy`, `place host busy` | free | (refused: the server said no) | usage | reserved | unknown (host: no copy, or stale; `--fail-open` turns it into 0 with the reason on stderr. `place busy`: the server cannot be reached) |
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

A repeated login, groups, name or mail header, or a login, name or mail value with a control character or bidirectional
mark, is refused with 400 like an identity header from an untrusted peer; a group entry that the register cannot carry
is left out, as on the socket (B7); an empty login header from a trusted peer is "no identity" (401). Built in
`identity::ProxyTrust::identify`.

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

## C. The designer's answers on `service-needs.md` (MCP entrance, section 6 and what touches it)

Not built: the MCP entrance waits for p-act (`Caller`, `Rejected`, `arguments_ok(action, params)`, the broker form). Each
entry below is the consequence for place's SPEC text.

### C1. 6, "Who the agent acts for" (answers 1, 2 and 4)

- **Old:** "The person is the one the approval names. The groups are the delegation's (`groups@procession` in the
  certificate inside the call's signature, `approval-formats.md` 3.1): a person delegates only groups they are in
  (R3), and from stage 3 the broker checks the person and the binding's `groups` (R10). place then applies its own
  rules (3.3) to that person and those groups, as for any other caller."
- **New:** "The core hands place a `Caller { person, groups }` built from the agent's certificate, at `rate` and at
  `perform`. At `rate` both are a claim: place may rate by them. At `perform` the person is verified. **The groups are
  true membership only under a verified clearance of stage 3** (the broker refuses a request whose delegation names a
  group the person is not in: a delegation can only narrow). Under the local approver and in stage 2 they are what
  the person's own pledge wrote, and place grants nothing by them. place therefore switches its agent entrance on
  only from stage 3, and the entrance is not built on the local approver (tests may construct a service by hand)."
- **Reason:** place grants by groups (`reserve_groups`, `admin_groups`); a group claim that nobody verified must not
  grant. Built: nothing yet. Consequence for code: `PlaceActions::perform` builds `Actor { credential: Full, surface:
  Mcp, call_id, login: person, groups }` and must not run at all before stage 3 is configured.
- **Phases, old:** "4. **Agents.** The MCP service with tools generated from `describe`, once `probe serve` runs stage 1
  and its service side is shared in `p-act`." **New:** "... once p-act has the broker form and a site is at stage 3."

### C2. 6.1, release of another's, and what a refusal reveals (answer 3)

- **Old:** "place then requires that person to be an administrator of the resource, by the delegation's groups;
  otherwise the outcome is `refused` and nothing is asked of anyone else."
- **New (added):** "`rate` returns `Rejected::NotAllowed` for this case, before anybody is asked. `rate` runs for a
  caller nobody has verified, so a refusal may reveal only what the register shows to every person who may see it
  (`open`): who holds what, and that one is not an administrator of a resource, qualify. At `perform` the groups are
  checked again, in place's own transaction, against the verified `Caller`."
- **Reason:** answers 3 and 10; place's exposure for these tools is `open` (6.1).

### C3. 6.1, adapter tool names and which adapter actions are offered (answers 9, 7, 5, 6b)

- **Old:** "one tool per action, named `place_<capability>_<action>` (`-` becomes `_`), its arguments `resource` plus the
  action's parameter schema, its rating the one the action declares. An action whose result is `secret-url` is not
  offered as a tool"
- **New:** "one tool per action, named `place_<capability>_<action>`; **the mapping is spaces to `_` only, so `-` stays**
  (`place_dcv_connect-new`). An action whose words are not valid action words (`[a-z][a-z0-9-]*`), or whose tool name
  is the same as another's, is not offered, and place logs it. An action whose result is `secret-url` is not offered.
  The parameters of a call are a list of strings, `resource` first. An adapter action's parameters are offered over
  MCP **only if** the adapter lists them in order (`params_order`, below), every one flattens to a string (text, enum,
  number, bool, timestamp), and there are no nested or array parameters; otherwise the action is not offered to
  agents. The tool list is fixed when the server starts: a SIGHUP that changes the adapters does not reach agents until
  restart; place logs that, and a call for a tool whose adapter is gone ends `unavailable`."
- **7.2, `describe`, added:** the action member `params_order`: "the names of the parameters, in the order a flat list
  of strings carries them; never the member order of the JSON object". An action without it is not offered over MCP.
- **Reason:** answers 5, 7, 9; the shared code joins words with `_` and keeps `-`.

### C4. 3.2 and 6.1, the length of a purpose over MCP (answer 8)

- **Old (3.2):** "`purpose` | text ≤ 200 chars, may be empty".
- **New (added to 6.1):** "A call's parameter is at most 512 bytes. Over MCP a purpose is therefore 200 characters or
  512 bytes, whichever is less; other entrances keep 200 characters. An `until` and a holder are far shorter."
- **Reason:** the stage-1 call form is frozen at 512 bytes per parameter. Built: nothing yet.

### C5. 6.1, what an agent is told after approval (answer 11)

- **Added to 6.1:** "A call that was approved and carried out answers `Done`: `rc` 0 if place did it, `rc` 1 if place's own
  rule said no after the approval (the answer record carries the closed code of 11.1: `held`, `full`, `not-allowed`,
  `retired`, ...). Arguments are judged before anyone is asked (`arguments_ok`, `rate`), never in `perform`. Nothing
  done and safe to repeat (the store was unavailable before any write) is `unavailable`; started and not completed
  is `failed`. There is no `rc` 2 or 3."
- **Reason:** answer 11. (Replaces my proposal of four `rc` values in `service-needs.md` 3.5.)

### C6. 6.1, ratings are re-checked (answers 10, 12)

- **Added to 6.1:** "The core re-rates a call immediately before `perform` with the same caller and refuses (`try-later`,
  `rating-rose`) if the rating rose; place checks once more inside its own transaction, because an adapter's `in_use`
  can change in the last instant. `rate` never waits on anything outside the process: no adapter call; it uses the
  cached status (`status_cache`), and with none the worst case (`in_use`)."

### C7. 5, the agent entrance (answers 13, 4)

- **Old (the table's agent row):** "agents | TCP `mcp_listen`, off by default | the approval system (section 6) | person
  and the delegation's groups"
- **New:** "agents | TCP `mcp_listen`, off by default, **loopback only** (`127.0.0.0/8` or `::1`, with a port) | the
  signed call (section 6) | the person, verified; the groups only from stage 3"
- **Added to 6:** "The agents reach `mcp_listen` through the TLS-ending proxy on place's server that people already
  need: it forwards one path to it and adds nothing place reads. **The agent entrance takes identity only from the
  signed call, never from a header**, and `trusted_proxies` does not apply to it."
- **12, `[server]`:** `mcp_listen` is empty or a loopback address with a port; any other value is a configuration error
  (`Config::check` to say so when the entrance is built; today it only checks that it parses).
- **Reason:** the designer's decision on loopback listeners.

### C8. 12, the agent entrance's settings (answer 4)

place's file repeats the common shared members (`host`, `service_key`, `used_dir`, `listen`, `max_waiting`) and,
when it exists, the broker form's; not the local approver's (`person`, `confirmed_key`, `automatic_key`,
`pledge_socket`, `pledge_uid`).

### B8. 3.4 and 9, what a template inserts into a PromQL query

- **Old (3.4):** "values are inserted URL-encoded (the server's auto-escape for this template kind)"; (9) "`status.query` is a
  PromQL instant query (a template, 3.4)".
- **New (proposed):** "A `link` template inserts values percent-encoded. A `status.query` and a `status.facts` query are
  templates of another kind: values are inserted **escaped for a PromQL string** (backslash, double quote, newline),
  never percent-encoded (percent-encoding would corrupt a value with a space or a quote, and a value without escaping
  would break out of the string)."
- **Reason:** one auto-escape ("this template kind") is named, two kinds exist. Built: the status templates are only
  syntax-checked at definition; nothing renders them yet.

### B9. 3.4, what is "dropped"

Built: a link that parses but does not render or gives a non-`http(s)` URL is not shown, and is listed in the import's
plan every time (the definition keeps it as given). A template that does not parse refuses the import ("checked first").
Old sentence "else the link is dropped and the import reports it" read this way; "templates" in 4's "checked first" is
read as syntax. If the owner wants a bad result to refuse the import too, one line in `import.rs` changes.

### B10. 12, reads take the write lock (for the owner)

`Store` has one kind of transaction, so every read (`list`, `show`, `who`, the notice, `busy`) takes SQLite's write lock
(`BEGIN IMMEDIATE`) like a write, and waits for a running write. At the size of this register and its call rates that
is invisible; a busy writer (an import of thousands of resources) would make reads wait. Kept on purpose for now: one
rule, one kind of transaction. If it matters later, `Store` gets a read-only transaction (a deferred one; in WAL mode
readers do not block writers). Not decided by anyone: for the owner to know.

### B11. 11.3, the command line as built

- **Added commands:** `place note <id> TEXT` (the operation "edit note" of 3.3 had no command), `place me`.
- **`adopt`:** `place adopt <id> LOGIN [--purpose] [--until|--for]`. The SPEC's `place adopt <id>` has the login come from
  an adapter's drift report, which does not exist yet.
- **`--holder LOGIN`** on `extend`, `release`, `share`, `unshare` and `hand-over`: whose reservation, for an
  administrator (the reservation is addressed by resource and holder, as on the web: one place per person).
  `release` already had it in the SPEC.
- **`list`:** `--free`, `--mine`, `--held`, `--retired` (one at most); retired resources are hidden otherwise (3.1).
- **`resource add|edit`:** members as flags (`--kind`, `--name`, `--label k=v`, `--reserve-group`, `--admin-group`,
  `--capacity`, `--capability NAME=JSON`) or `--json FILE` (the whole definition, read with `p_ermit::json`); `edit` also
  `--unlabel` and `--remove-capability`; `retire --undo` brings it back.
- **Times:** `--until` takes `18:00` (today in the system zone, tomorrow if that has passed), `2026-11-20T09:00` (system
  zone) or a time with an offset or `Z`; `--for` takes `<digits>` and `s`, `m`, `h` or `d`. Answers show times in UTC
  with a `Z` (unambiguous in a log); the SPEC says "times in the browser's time zone" for the web UI only.
- **Direct mode, interim:** the SPEC has the command line use the Unix socket or the API with a token. Neither exists. Until
  they do, `place` opens the database itself, as the running account (person: uid, NSS groups, root an administrator). The
  database is 0600 for the server's account, so only that account and root can run it. `--database` and `--config` choose
  files. When the API exists the commands go through it. **This is the one place the command line decides nothing of its own
  and also trusts nothing but the uid.**
- **Exit codes:** 0 done, 1 refused or failed, 2 usage, 3 `busy` found a reservation (the table of B1). `--format json`
  writes the error record to standard output.

### B12. 11.1, requests that change something need `Content-Type: application/json` (cross-site requests)

- **Old:** nothing; 5.1 says the proxy authenticates the browser.
- **New (proposed):** "Every request other than `GET` carries `Content-Type: application/json` (a body of `{}` will do),
  else 415. Reason: a page on another site can make a browser send a cross-site `POST` with a simple content type
  (`text/plain`, a form) and the proxy's cookie, and without this rule place would take it as the logged-in person; a
  cross-site request with `application/json` needs a preflight, which place never answers."
- Built in `server::dispatch` and tested (`anything_that_changes_needs_a_json_content_type`). The web UI's forms and
  `htmx` have to send JSON or this header.

### B13. 11.1, the routes as built

Same list as the SPEC with these additions or readings (each in one place, `server::parse_route`):
- `GET busy?resource=a&resource=b&label=k=v`: many at once (the command line's `place busy` with labels); `GET
  resources/<id>/busy` is one resource. Both give a `busy` record (`code` 0 or 3).
- `PUT resources/<id>`: replace the definition of a `ui` resource; `PATCH resources/<id>`: change members (`ResourcePatch`),
  or `{"retired": false}` alone to bring it back; `DELETE resources/<id>`: retire.
- `PATCH reservations/<rid>`: exactly one of `until` (a time, or `null` to remove), `share`, `unshare`, `hand_over`.
- `DELETE reservations/<rid>` and `POST resources/<id>/reservations` take `login` and `groups` in the body **with a host
  token only** (anyone else naming them gets 400).
- `GET resources/<id>/history?limit=&before=`: a page, oldest first, with `next_before`.
- `GET events`: Server-Sent Events, `event: change`, `id:` the event's sequence number, the data is the event record;
  `?since=<seq>` or `Last-Event-ID` resumes; without either only new events are sent. A keep-alive comment every 15 s.
  Needs a read scope or a person; a host token may not listen.
- `GET adapters` answers an empty list until adapters exist; `POST resources/<id>/actions/...` answers 404.
- `GET/POST tokens`, `DELETE tokens/<id>`: a person manages their own person tokens, administrators the others; a token
  never manages tokens (403).
- **Errors:** the closed list gets `unauthenticated` (401) and `not-found` (404, no such route) beside the two of B4;
  statuses: `invalid` 400, `unauthenticated` 401, `not-allowed` 403, `unknown-*` 404, `held`/`full`/`retired` 409,
  `adapter-refused` 422, `adapter-failed` 502, a store that failed 503 (`unavailable`), body too large 413, wrong
  content type 415. 304 for `notice` with a matching `If-None-Match`.
- Query strings with an unknown or a repeated parameter, bodies with an unknown member, a repeated key or text that fails
  the rule for strings from outside are 400.

### B14. 5.1 and 5.2, what an entrance refuses

- On the Unix socket an `Authorization` header or any identity header is refused (400): the socket takes the kernel's
  identity only. On the TCP listener identity headers together with a bearer token are refused (400). An identity header
  from a peer that is not a trusted proxy is refused (400, logged as a warning), never read as "anonymous".
- A person makes their own person token on the local socket too (surface `cli`), not only in the web UI.

### B15. 12 and 11.3, `listen = ""`, `--direct`

- `server.listen` empty means no TCP listener (only the local socket), like `mcp_listen`.
- The command line goes through the server's socket (`server.socket`, or `--socket`). `--direct` opens the database itself
  and is for the server's account and root only (the file is 0600); it needs `--database` or `server.database`.
- `place serve` runs the socket, the TCP listener if `listen` is set, and the 30-second sweep, until SIGTERM or Ctrl-C;
  it removes its socket on the way out.

### B16. The API's JSON relies on validation at entry

README: strings from outside are put out "by validation where it enters, or by the escape form where it is put out". The
API writes JSON from the register as stored (every string passed `p_ermit::text::check` when it was written); the command
line escapes what it prints anyway (`shown`), for a register that someone edited by hand. A client of the API that shows
text to a person should escape too.

### B17. 11.2, the web UI as built (first version, without htmx)

- **Pages (GET only):** `/` (list: cards, filters `kind`, `label=k=v`, `state`, "mine" first, live), `/resources/<id>` (attributes,
  labels, links, reservations with their actions, note, history of 20, retire for administrators of `ui` resources),
  `/admin` (a person's own tokens and a new person token; for server administrators also read and host tokens, and a new
  virtual resource; imports are by `place import` or the API), `/assets/...`. No identity from the proxy: a page that
  says so (401). A token is not for pages (403).
- **Changes are API calls** that `assets/app.js` sends as JSON, so that B12 holds (forms carry `data-api`, `data-method`, and
  fields with `data-type` `text|int|time|list|json|bool`, `data-null-empty`, `data-prefix`; buttons carry `data-api`,
  `data-json`, `data-confirm`). Times are sent in UTC and shown in the browser's zone by the script; without the script
  they show UTC. **Without JavaScript the page reads but does not change anything.**
- **htmx is not used yet.** The SPEC names htmx and its SSE extension; they are vendored files the owner has to provide
  (`assets/vendor/README.md`). Until then `app.js` also does what htmx would do here: it reloads the page when the event
  stream (`/api/v1/events`) reports a change and nobody is typing. When the files arrive the base template loads them, and
  no `json-enc` extension is needed (README of the vendor directory says how: keep `app.js` as the sender, or register a
  small extension of our own). If the owner prefers to keep it as it is, the SPEC's "htmx" can become "a small own script".
- **Policy:** `Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src
  'self'; font-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'`, plus `X-Frame-Options: DENY`,
  `X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin`, `Cache-Control: no-store` for pages. No inline script or
  style anywhere (tested on every page). Assets: `/assets/NAME?v=<12 hex of the SHA-256>`, `public, max-age=31536000,
  immutable`; without `?v=`, `no-cache`; ETag and 304; assets are not secret and need no identity.
- **Text from outside:** each string goes through `p_ermit::text` (control and bidirectional characters shown as
  `\u{202e}` and the text cut) and then through askama's HTML escaping; link URLs are `http(s)` (3.4) with `rel="noopener
  noreferrer"`. Tested with `<script>`, attribute break-outs, a hostile display name from the proxy, and control and
  bidirectional characters put into the register behind the door's back.
- **Not in the first version:** the drift mark and adapter panels (no adapters), adapter forms, a page for imports, the
  release of another's reservation by a *request to the holder*, any text in languages other than English.

### B18. 8, the host side as built (phase 2)

- **`place host sync`** (a service; `--once` for one poll): `GET /api/v1/resources/<id>/notice` with the host token and
  `If-None-Match`; writes `/run/place/reservation.json` atomically (0644, explicit) with `fetched_at` = the last successful
  answer, also on `304`. If the copy is missing or unreadable it asks without the tag. A failing poll leaves the copy as it
  was. One log line when it starts failing and one when it works again. The answer is read with `p_ermit::json` (a repeated
  key refused), must be a `notice` of this resource, and its text must pass the rule for strings from outside, or nothing is
  written.
- **`place host claim` / `unclaim`** (helpers run as root through `sudo -n`): the caller is `SUDO_UID` only (argv names nobody),
  `SUDO_USER` must equal the account of that uid, the groups are read with `p_ermit::peer::account_groups` and a failing
  lookup refuses (as on the socket, B7); then `POST resources/<id>/reservations` / `DELETE resources/<id>/reservations` with
  `{login, groups}`; then one `sync`. **The server unreachable: refused, naming the server.** The register's rules apply to that
  login as to anyone (a host naming administrator groups does not become an administrator; it cannot release another's place).
- **New route** (B13 addition): `DELETE resources/<id>/reservations` releases the caller's own place of that resource. A host
  has no reservation identifier to name (its token reads only the notice and busy), so the SPEC's `DELETE reservations/<rid>` is
  not enough for 8.4.
- **`place reserve` / `place release` on a host** (a `[host]` table with a `server`, and neither `--socket` nor `--direct`):
  `sudo -n /usr/bin/place host claim [id] --purpose .. --until ..` / `unclaim`; the resource defaults to `host.resource` or the
  short host name; `--holder` is refused (administrators use the server). `PLACE_BINARY` overrides the path the sudo rule names
  (for tests and unusual installs).
- **`notice`** prints nothing for a login that is allowed, a free host, no copy or an unreadable one, and only when a session
  opens (`PAM_TYPE`, if set, is `open_session`); `--desktop` runs `notify-send` where there is one and else prints (the SPEC names
  `notify-rust`, not available here). **`gate`** exits 1 only when sure (B1's table): a missing, stale or unreadable copy, no
  `PAM_USER`, or a group lookup that fails while the copy names exempt groups, all let the login through. **`busy`** says
  "unknown" (4) for a copy that cannot be used.
- **`install` / `uninstall`**: only the PAM services named in `host.pam_services` (never `cron`, `sudo`, `su`, `systemd-user` or the
  console login); the gate line goes before the first `account`/`@include` line, the notice line at the end, each ending in
  `# p-lace host`; `uninstall` removes exactly the marked lines and the three files (autostart, `p-lace-host.service`, a tmpfiles
  line for `/run/place`) and restores the originals byte for byte; modes of existing files are kept; `--root DIR` writes under
  `DIR` (images, tests). It does not run `systemctl`, write the sudoers rule (`contrib/p-lace-sudoers.example`) or the token.
- **https only for the token:** `host.server` must be `https://`, or `http://` to a loopback address; anything else is refused before a
  token is sent. The token file is read by the secret rules (a regular file, 0600, owned by root or the running user) and is never
  in an error.
- **For the proxy documentation (Remote-Name):** every request through the proxy states the person again, and place takes the
  display name and mail **from that request**: a request without `Remote-Name` clears the stored name, and a request with a
  different one replaces it. The proxy must send `Remote-User`, `Remote-Groups`, `Remote-Name` and `Remote-Email` on every
  request (or none of the optional ones, if the names are not wanted: then holders are shown by login). The same holds for the
  groups: removing a person from a group takes effect at their next request (5.1).

### B19. 11.2, the web UI on htmx (the owner's answer to B17)

The owner wants a library for the page, so the SPEC's htmx with its SSE extension stays (B17's "a small own script" is withdrawn).
Built: every request of a page is htmx; the page's `#content` refreshes on the server's events (`sse:change`) and after a change
the page itself made (`place:changed`), and is held back while someone is typing. The one thing htmx cannot do, the JSON content
type and typed members (B12), is a ~25-line extension of our own (`place-json` in `assets/app.js`); **json-enc is not needed**
(it would still send strings, not times, lists or numbers). Vendored: htmx 2.0.4 and htmx-ext-sse 2.2.2 with their SHA-256 in
`assets/vendor/MANIFEST`. htmx is configured without eval and without inline styles so that the Content-Security-Policy of B17
stands unchanged. Without JavaScript the pages still read.

### B20. 8.1 and 12, outgoing URLs and TLS of the host side (built, for the owner to confirm)

- **Old (12, `[host]`):** `server = ""  # https://place.example.org`, `token_file = "/etc/p-lace/host-token"`; 8.1 says nothing about how the host
  verifies the server.
- **Open point:** the host sends a bearer token to `host.server`. The workspace has one rule for outgoing URLs and TLS (`p_act::pact::bundle::
  check_url`: https with a DNS name, or plain http only to a strict loopback literal; TLS 1.3 only, ring, one root from a PEM). `UreqApi` does
  not yet follow it: https to any host (an IP literal too), http to `localhost`, TLS 1.2 allowed, public CA roots only, no way to give a site CA. A stopgap
  refuses credentials, a fragment, spaces and non-ASCII in `host.server`.
- **New (proposed):** "`[host] tls_root` is the path of a PEM file with the one CA certificate the host trusts for the server (read by the secret
  rules of the workspace, or the settings rules: it is not secret, so the settings rules); without it the host trusts the system's public roots only if
  the owner allows that, else refuses `https`. `host.server` must pass the workspace's URL check; TLS is 1.3 only."
- **Waits for:** p-act (or p-ermit) to export a dependency-free URL check and a small TLS client helper (1.3 only, ring, one root from a PEM). Then
  p-lace adds `tls_root` and calls them (see `REPORT.md`, "Outgoing URLs and TLS"). Until then a host over `https` to a private CA cannot be tried.

- **Built (closes the open point):** `[host] tls_root` as proposed (a PEM path under the settings rules, required for an https server, the site's one root, no public
  roots), `host.server` through the workspace's `check_url` (so `http://localhost` is refused: plain http only to a strict loopback literal), TLS 1.3 only through
  `p_act::https::agent`. The SPEC's `[host]` example gets `tls_root = "/etc/p-lace/root.pem"` and `server` must be https with a DNS name or a loopback literal over http.
