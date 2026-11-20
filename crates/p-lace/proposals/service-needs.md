# p-lace and `p_act::service`: what place needs, and what does not fit

> **Status after the designer's answers (relayed 2026-11-19).** Sections 2, 3 and 5 below are my original findings;
> where an answer settled one, a line marked **Settled** says how. The consequences for place's SPEC are in
> `spec-changes.md`, part C. Summary: p-act adds `Caller { person, groups }` at `rate` and `perform` (the groups are
> true only under stage 3, so place enables its agent entrance only from stage 3), `rate` returns
> `Rejected::{Invalid, NotAllowed, TryLater}`, `arguments_ok(action, params)`, `check_catalogue` by tool name (`-` stays
> in a tool name), `Rating::within`, a re-rate by the core before `perform`; positional parameter descriptions come
> later; the catalogue is fixed at start. Place changes: `rc` 0/1 only, a purpose over MCP is 200 characters or 512
> bytes, adapter actions are offered only with `params_order` and flat parameters, `rate` never calls an adapter, no
> MCP entrance on the local approver, loopback `mcp_listen` behind the TLS proxy, identity only from the signed call.
> Nothing of this is built.

Read on integration at 119a852 (`crates/p-act/src/service/*`, `limits.rs`, `call.rs`, `sign.rs`). No code was written
or run for this; every statement is from reading. "Fits" means I found nothing in the way; "does not fit" is a finding
for the designer, with what I would ask for.

## 1. What `place` would write: its `Actions`

| Member | Place's part |
|---|---|
| `name()` | `"place"` (SPEC 6: "the service name in a call is `place`") |
| `instructions()` | one text: what the register is, that who holds what is open, that changes are asked, that release of another's is for administrators, argument order per tool (see 3.3) |
| `catalogue()` | the core tools and the adapter tools (below) |
| `arguments_ok(params)` | none: see 3.2 (it does not know the action) |
| `rate(action, params)` | the rating rule of SPEC 6.1, data not code (`p-robe/proposals/rating-rule.md`) |
| `perform(approved, call_id, until, action, params)` | opens `Core` (blocking, sync) and calls the operation; the call identifier goes into the event (`Actor.call_id`, surface `Mcp`) |

Catalogue (action words are lower case, `[a-z][a-z0-9-]*`, joined by `_` into the tool name; so the action of
`place_reserve` is `"place reserve"`):

| action | params (positional) | rating, worst case | `host_text` |
|---|---|---|---|
| `place list` | kind, label `k=v`, state, mine (each may be empty) | open, none, none | **true** (purposes, notes, names) |
| `place who` | resource | open, none, none | **true** |
| `place reserve` | resource, purpose, until (empty = open-ended) | open, recoverable, none | false (the person's own words come back, nothing written by others) |
| `place extend` | resource, until (empty = remove) | open, recoverable, none | false |
| `place release` | resource, holder | open, **lasting, outage** (the cases of 6.1 rate lower in `rate`) | false |
| `place <capability> <action>` | resource, then the action's parameters | the action's declared rating | true if its result is `text` or `url`; a `secret-url` action is **not offered** |

Per owner decision 5, every tool that returns text other people wrote carries the mark; I take `list`, `who`, and any
adapter action with a `text` result, and the shared `answer` writer's escaping applies to what they return.

`perform` for `place reserve`: build `Actor { login: person, groups: delegation groups, surface: Mcp, call_id, credential:
Full }`, call `Core::reserve`, and answer with `Outcome::Done { rc, answer }` (see 3.5 for what rc means here).

## 2. What it needs from the shared code that is not there yet

These are the things I cannot do with the trait as it is. Each one is a request, not a workaround.

1. **The person, per call, at `rate` and at `perform`.** **Settled:** `Caller { person, groups }` to both.  `rate(action, params)` and `perform(approved, ...)` get neither.
   Place needs the person (the login the approval names; `signature_person` already reads it in `handle_with`) in both.
   `place_release`'s rating depends on whether `holder` is that person (SPEC 6.1, R9), and every operation acts as them.
2. **The delegation's groups, per call, in `perform` (and in `rate`).** **Settled, with a limit:** same `Caller`; the groups grant only under a verified stage-3 clearance (`spec-changes.md` C1).  SPEC 6: "the groups are the delegation's
   (`groups@procession` in the certificate inside the call's signature)". `sign.rs` knows the extension, the service core
   does not hand it over. Place applies `reserve_groups` and `admin_groups` to exactly these.
3. **A refusal before anybody is asked that is `not-allowed`, not `invalid`.** **Settled:** `rate` returns `Err(Rejected)` (C2).  SPEC 6.1: releasing someone else's
   reservation without being an administrator by the delegation's groups gives outcome `refused`, "nothing is asked of
   anyone else". `rate` returns `Err(words)`, which the core turns into `refused/invalid` (`params-not-accepted`).
   Place needs `rate` to be able to say `Refused(NotAllowed)` (and, for a stale decision, `TryLater`).
4. **More than one person per service.** **Settled:** the entrance waits for the broker form and stage 3 (C1, C8).  `Trust` is one person with two approval keys and one `pledge_socket`
   (`Approver::Local`, stage 1). Place serves a whole site: any person may call it, and their approval comes from their
   own machine. That is the broker's form (stage 2+, clearance, directory of keys); place **cannot be served by stage 1
   at all** except as a single-person toy. Not a defect of the code, but the MCP entrance has to wait for that form, and
   `SHARED_MEMBERS` (`person`, `confirmed_key`, `automatic_key`, `pledge_socket`, `pledge_uid`) are the wrong members for
   a place file: place's `[server]` would need `broker` members instead. I will build my file around whatever
   `Approver::Broker` turns out to be.
5. **A catalogue that can change.** **Settled:** fixed at start, restart to change (C3).  `catalogue(&self) -> &[ToolSpec]` is checked once at start. Place's adapter tools are
   generated from `describe`, read at start **and on SIGHUP**, and an adapter whose `describe` fails loses its tools
   (SPEC 7.2). A `&[ToolSpec]` borrowed from `&self` cannot be swapped without leaking or taking the whole service
   down. Options: (a) place restarts its MCP service on SIGHUP (acceptable if `Service` can be rebuilt cheaply and the
   listener kept: needs `serve_async` to take a replaceable service); (b) `catalogue()` returns `Arc<[ToolSpec]>` or a
   guard; (c) the adapter tools are fixed at start and a SIGHUP of the adapters does not reach MCP until restart. I would
   take (c) first and say so in the SPEC; `listChanged:false` already says the list does not change under a client.

## 3. What in the shape does not fit a second service (or is wrong for place)

### 3.1 `param_max_len` ≤ 512 bytes vs a `purpose` of 200 characters

**Settled:** 512 stays; over MCP "200 characters or 512 bytes, whichever is less" (C4).

`MAX_PARAM_BYTES` is 512 bytes. A purpose of up to 200 characters is up to 800 bytes in UTF-8. Place's SPEC allows 200
characters. Either place's MCP limits the purpose to 128 characters of 4-byte text (nobody notices), or the limit is
raised for all. I would **limit in place** (`arguments_ok` per tool; see 3.2) and document it; no change needed in
p-act, but the SPEC's "200 chars" is then 200 characters or 512 bytes, whichever is less, over MCP.

### 3.2 `arguments_ok(&self, params)` has no `action`

**Settled:** `arguments_ok(action, params)`; positional descriptions (`prefixItems`) later, before phase 4. Place still enforces everything itself.

"Said once for all of them, before any is looked at": one class for every tool of a service. Place's tools differ:
a resource id is `[a-z0-9][a-z0-9._-]{0,62}`, a purpose is free text, an `until` is a time, a holder a login. The
per-tool `ToolSpec.param_pattern` is **one pattern for every parameter of the tool** ("as data for the client"), so it
cannot describe `reserve(resource, purpose, until)` either. Place would put its real checks into `rate` (Err =
`invalid`) and leave `arguments_ok` as the loosest class (printable, ≤512 bytes). That works but makes `rate` the
checker and `arguments_ok` a no-op for place. Request: give `arguments_ok` the action (`arguments_ok(action, params)`),
and let a `ToolSpec` carry per-position descriptions (name, pattern, maximum length), which also fixes 3.3.

### 3.3 Arguments are positional strings; SPEC 6.1 has named arguments, and adapter actions have JSON Schemas

**Settled:** parameters stay a list of strings; adapter parameters are offered only if flat and listed in `params_order`; nested or array parameters are not offered to agents (C3).

The listing's `inputSchema` is always `{params: [string], claim}`. The model does not see `resource`, `purpose`, `until`
as names; the order has to live in the description (600 characters, "the rating first") and in `instructions()`.
Adapter actions (7.2) have a JSON-Schema parameter object (enums, numbers, arrays); over MCP they would have to be
flattened to strings by place, in `describe`'s property order, and checked again in `perform` against the schema.
Fits, with the cost of long descriptions. A per-position description in `ToolSpec` (3.2) would remove it.

### 3.4 Tool names: hyphens, digits and the `place_` prefix

**Settled:** `-` stays (`place_dcv_connect-new`), `check_catalogue` compares tool names, an invalid or colliding action is not offered and logged (C3).

The tool name is the action's words joined by `_` (`tool_name`: only spaces are replaced). A word is `[a-z][a-z0-9-]*`.
SPEC 6.1 says adapter tools are `place_<capability>_<action>` with `-` becoming `_`. With the shared code an action
`dcv connect-new` is the tool `dcv_connect-new`, not `place_dcv_connect_new`, and two actions that differ only by `-`
vs space would collide in the tool name while `check_catalogue` (which compares actions) sees two. Also an adapter whose
capability or action name starts with a digit has no valid tool name. Place will: use `place` as the first word (so the
tool is `place_dcv_connect-new`), keep `-` (SPEC change: "`-` stays"), and refuse at catalogue build an adapter action
whose words are not valid or collide, logging it (not offering the tool). I would also ask `check_catalogue` to
compare **tool names**, not actions.

### 3.5 `Outcome::Done { rc, answer }` and `answer::header(noun, verb, host, ts)`

**Settled, differently from what is proposed below:** only `rc` 0 (done) and `rc` 1 (place's own rule said no after approval, code in the record); no `rc` 2 or 3: nothing done and repeatable is `unavailable`, started and not completed is `failed`; arguments are judged before anyone is asked (C5).

`rc: u8` and the header (`noun`, `verb`) come from the diagnostics world (a verb's exit code, a record per line). For
place: `rc` 0 = the operation was done, 1 = place's rules refused it after approval (the answer record carries the
closed code: `held`, `full`, `not-allowed`, `retired`, ...), 2 = invalid arguments caught at `perform`, 3 = unavailable.
`noun` = `place`, `verb` = the action's words. This fits, but it is a convention place has to write down (and the
SPEC's closed list of error codes becomes the `code` of an answer record); "refused" in the agent's class stays what
pledge and the broker said before the approval. No change needed in p-act; a note in `agent-to-service.md` would help.
The writer's field limit (`FIELD_MAX` 1024 bytes) is fine for a purpose; `ANSWER_CAP` 1 MiB fits `place_list`.

### 3.6 What was rated is not what is true at `perform`

**Settled:** `Rating::within` is public; the core re-rates before `perform` and refuses (`try-later`, `rating-rose`); place checks once more in its own transaction (C6).

The request is rated and approved, then `perform` runs after a wait of up to 10 minutes. `place_release` is rated
"recoverable/none" if no adapter reports `in_use`; by `perform` the desktop may be in use. `Approved` carries what was
approved, so place's `perform` must **re-rate** and refuse (`rc` 1, code `try-later`, an answer record saying the
rating changed) if the new rating is above the approved one. Needs `Rating` to be comparable (`<=` per axis); I did
not find a public ordering. Not a defect, a request: expose `Rating::within(other)`.

### 3.7 Blocking `perform` and a SQLite writer

**Settled:** `rate` does not call an adapter: cached status, else the worst case (C6).

`perform` is blocking, called on a blocking thread, for each waiting call (up to `max_waiting`). Place's `Core` is
synchronous; the store has a mutex around the connection (SQLite writes are serial anyway). `Actions: Send + Sync`
holds if the store does. Fits. One consequence: a slow adapter `status` call (needed to rate `place_release`) happens
in `rate`, before the person is asked, on the same blocking thread. A hung adapter would hold that thread for the
adapter's own time limit (60 s by default), so `rate` must not call the adapter: place will use the cached status
(`status_cache`) and, if there is none, the worst case (`in_use`).

### 3.8 Loopback-only MCP listener

**Settled:** through the TLS-ending proxy that people already need; it forwards one path and adds nothing place reads; identity only from the signed call, `trusted_proxies` does not apply (C7).

The designer's decision: `mcp_listen` is empty (off) or `127.0.0.0/8` / `::1` with a port. Place's server is one for a
site; the agents' signers (`pact`) run on persons' machines. A loopback-only listener is reachable only from the same
host. **How does an agent on a person's machine reach it?** (a tunnel, a reverse proxy on the server, `pact` on the
server?) I cannot answer this from the code. It decides whether the entrance is usable at all, and whether
`trusted_proxies` and the MCP entrance share a proxy. Question to the designer.

### 3.9 Smaller points

- `Service::open` makes the identifier directory (0700) and keeps used identifiers on disk. Place has a database that
  could hold them, but the shared code's one-file-per-identifier store is fine and independent of the register; keep.
- `SHARED_MEMBERS` includes `host`: place's server is one host; fine. The service's certificate set-up (`setup.rs`,
  `service-key-cert.pub`, `probe setup` wording in its messages) takes the noun as an argument; I saw no probe word left
  in the core's code outside tests and the syslog tag in `audit.rs` tests. (`Syslog::new("probe", ...)` is in a test.)
- `BODY_MAX` is 64 KiB: enough for a call (`MAX_CALL_BYTES`) and its signature.
- `max_waiting`: one thread per waiting call; place expects few agent calls; a small default (e.g. 8) is right.
- The audit line has `person=`, `action=`, `exact=`; place's event already records the call identifier, so the audit line
  and the event can be matched.
- Instructions (`initialize`) are one text: place's would be long (the adapters); keep it to the core tools and say that
  more tools may exist.

## 4. What I will do when the entrance is built (not now)

1. Write `PlaceActions` (the table in section 1) over `Core<SqliteStore>`; its catalogue fixed at start.
2. Put the rating rule in data (`rating-rule.md`), tested against the table of SPEC 6.1.
3. Test: tools generated from `describe` with secret actions absent, `place_release`'s three cases, release of another
   refused without the administrator group **before** anyone is asked, `host_text` on `list` and `who`, the escaping of
   a purpose containing a C1 control character and a bidirectional mark, and the call identifier in the event.

## 5. Requests to p-act, in one list

**All settled** (1-5, 7 by the answers above; 6 and 8 as noted in each section); what remains for place is C1-C8 of `spec-changes.md`.

1. `rate` and `perform` receive the person (login) and the delegation's groups.
2. `rate` may refuse with `NotAllowed` (and `TryLater`).
3. `arguments_ok` receives the action; `ToolSpec` can describe parameters by position (name, maximum length, pattern).
4. `check_catalogue` compares tool names.
5. `Rating` comparison exposed (`within`).
6. The approver for many persons (broker form) before place's entrance; `SHARED_MEMBERS` then differ for place.
7. A decision on a changing catalogue (a restart is enough for place if `serve_async` can be rebuilt around the same
   listener).
8. Answer: how an agent on another machine reaches a loopback-only listener.
