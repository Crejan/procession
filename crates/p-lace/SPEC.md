# p-lace - specification

Resources and who holds them: a register of things people reserve, and the
service that keeps it. Binary `place`.

A resource is anything a person can hold for a while: a workstation, a
realtime host, a GPU server, a lab instrument, a power drill. Holding it is
a fact others can see, and nothing more: what one does with the resource is
not the core's business. What follows from a reservation is done beside the
core: a host learns who holds it and warns others at login (`notice`, built
in, section 8); a remote desktop starts on a reserved workstation (`dcv`, an
**adapter**: an executable bound to the core by one generic contract,
sections 7 and 10).

It replaces `dcv-manager` (Python, a web app that reserves remote-desktop
workstations): its reservation becomes the core, its desktop handling the
`dcv` adapter (section 13). `dcv-manager` stays as it is until this has
replaced it.

License: MIT OR Apache-2.0.

Status: the crate exists. Phase 1 is built (the core, the import, the web UI
with SSE, the local command line, tokens, `place busy`) and so is phase 2
(host tokens, `place host sync`, `notice`, `claim` and `unclaim`, status
sources in the API, on the command line and on the pages). Of phase 3 the
adapter contract of section 7 is built (its wire format in the crate
`p-lace-adapter`, `describe`, status and drift, actions, reconciling with the
register, panels and forms, `place act`) and tested against a dummy adapter
(`src/bin/place-dummy-adapter.rs`) and fixture adapters. The `dcv` adapter
is not part of this crate: it lives in fundament, beside the role
`dcv_server`. Nothing was run against a real DCV host: whether a desktop
starts is tested at the integration. The MCP service (phase 4) is not
built. The name is a working name.

## Scope

- One server per site: one register, one database, one web UI. **The
  register is the one source of truth for reservations.** Everything else
  (the file on a host, the seat record of a DCV host, metrics) is a copy or
  a fact of its own, never a second register.
- Callers: people in a browser (behind the site's auth proxy), people on
  the command line (on the server, or on a host for that host), scripts,
  lifecycle tooling, hosts (their own reservation), agents (MCP, through
  the approval system).
- Resources come from the site's provisioning as a file (section 4);
  virtual resources may also be created in the web UI.
- Non-goals in v1: no login of its own (no OIDC, no passwords); no
  calendar of future bookings; no billing or quotas; no inventory beyond
  what is imported; nothing in the core or the UI that knows a particular
  adapter; no notification channels (mail, chat).

## 1. Architecture

```
browser ──▶ auth proxy ──(headers)──▶ ┐
script  ──(token)───────────────────▶ ├─ place serve ── SQLite (the register)
CLI on the server ──(Unix socket)───▶ │     ├─ core: resources, reservations, history
agent ──(MCP, signed call)──────────▶ │     ├─ notice: read model per host
                                      │     ├─ status sources ──▶ Prometheus
host ── place host sync / claim ────▶ ┘     └─ adapters (exec, JSON in/out)
   │      (host token, pull)                     └─ dcv ──SSH, sudo──▶ seat helpers (seat protocol)
   └─ /run/place/reservation.json ◀── written by place host sync
          ▲ read by PAM, the desktop notice, place host busy
```

- **The core decides, once.** Who holds a resource, whether a reservation
  may be made, extended, shared, handed over or released: one function each,
  one transaction each. Front ends, hosts and adapters never decide this.
- **Adapters react and act; they do not hold.** After a change an adapter
  asked to learn of, the core has it make its target as the register says,
  by its own means; it offers
  actions and status that the core and the UI show without understanding
  them. Its failure never undoes or blocks a reservation; it is shown
  beside it.
- **Hosts pull.** A host asks the server for its own reservation and keeps
  a copy; what runs at login or before a lifecycle action reads only that
  copy. The one path from the server to hosts is the `dcv` adapter's SSH
  to the seat helpers, and only on hosts with that capability.
- One binary: `place serve` is the server, `place host ...` the host side,
  everything else the command line. An adapter is a program of its own;
  none ships with place (the `dcv` adapter lives in fundament, section
  10).

## 2. Terms

| Term | Meaning |
|---|---|
| person | a human, known by a login name: the name the auth proxy asserts, the name an approval names, and the POSIX login on hosts. All three must be the same name, in the one syntax of a person's name (`doc/approval-formats.md`, section 2); a login that enters place in another form is refused |
| group | a name the auth proxy asserts for a person, the delegation names for an agent (section 6), or a host reports for its local user (8.4) |
| resource | a thing that can be reserved: an id, a kind, labels, attributes, links, an optional status source, who may reserve it, a capacity, its capabilities |
| reservation | one person holding one place of one resource: holder, purpose, since, an optional end, the persons it is shared with |
| holder | the person a reservation belongs to |
| sharee | a person the holder lets use the resource beside them; a sharee holds nothing |
| hand-over | the holder makes another person the holder of the same reservation |
| release | the end of a reservation: by the holder, by an administrator, or by its end time; retiring its resource ends none (section 4) |
| administrator | a person in a group of the resource's `admin_groups` or of the server's `admin_groups` |
| capability | a name a resource lists, with settings: `notice` (built in) or the name of an adapter (`dcv`) |
| adapter | the executable the configuration binds to a capability, called by the core under the contract of section 7 |
| source | who owns a resource's definition: an import source by name, or `ui` |

## 3. Core

### 3.1 Resource

| Field | Type | Meaning |
|---|---|---|
| `id` | `[a-z0-9][a-z0-9._-]{0,62}` | unique on the server; for a machine, its short host name by convention |
| `kind` | same charset | free word: `workstation`, `realtime-host`, `instrument`, `tool`. Filters and templates use it; the core gives it no meaning |
| `name` | text, 1-100 chars | display name; defaults to `id` |
| `labels` | map text → text | for filters and link templates (`room`, `team`, `class`) |
| `attributes` | map text → JSON value | facts shown on the resource page (hardware: CPU, memory, GPUs, serial numbers). Shown, never interpreted |
| `links` | list of `{title, url}` | `url` a template (section 3.4) |
| `status` | optional `{query, facts}` | a status source (section 9) |
| `reserve_groups` | list of group names | who may reserve; empty means nobody but administrators |
| `admin_groups` | list of group names | who may administer this resource in addition to the server's administrators |
| `capacity` | integer ≥ 1, default 1 | how many reservations may run at once. 1 is exclusive. A person holds at most one place of a resource |
| `capabilities` | map capability → settings (JSON object) | `notice` and adapters, with their settings; an adapter's settings are validated against its `settings` schema (7.2) |
| `note` | text ≤ 200 chars | a free note anyone who may reserve may edit (dcv-manager's description); not part of the import |
| `source` | text | `ui` or the import source's name |
| `retired` | timestamp or none | retired resources take no new reservation and are hidden by default |

### 3.2 Reservation

| Field | Type | Meaning |
|---|---|---|
| `id` | UUID v7 | |
| `resource`, `holder` | | |
| `purpose` | text ≤ 200 chars, may be empty | what the holder says they do; shown to everyone, and in the host notice |
| `since` | timestamp | |
| `until` | timestamp or none | none (the default) means open-ended: the reservation never expires and ends only by a release. With an end, the server releases it at that moment |
| `shared_with` | list of persons | the sharees; a hand-over empties it |
| `logins` | list of logins | further accounts the holder uses on the resource (a shared desktop account, 10.2); set by an adapter action, never by the core; a hand-over keeps them |

**A reservation never expires unless it was made with an end.** That is
the existing seat protocol's rule and dcv-manager's practice, and it is
kept: an abandoned reservation is freed by an administrator, not by a
timer. A reservation with an end is released by the server at that time
(checked every 30 seconds; the release is recorded with reason `ended`).

### 3.3 Operations and who may do them

| Operation | Who | Rule |
|---|---|---|
| reserve | a person in `reserve_groups` | resource not retired; fewer than `capacity` reservations; the person holds none of it. `until`, if given, in the future, at most `max_until` ahead (setting, default 90 days) |
| extend | holder, administrator | sets, moves or removes `until` |
| share / unshare | holder, administrator | sharees must be persons the server has seen (5.4) |
| hand over | holder, administrator | the new holder must be in `reserve_groups` and hold none of the resource; for a person whose groups are too old (5.4), an administrator releases and `adopt`s instead (adopt does not look at `reserve_groups`). The reservation keeps its `logins`; its sharees are cleared, and the new holder shares again if wanted |
| release | holder | |
| release another's | administrator | recorded with who did it; the holder sees it on their next visit |
| adopt | administrator | makes a reservation for a holder an adapter reports (drift, 10.3); the same rules as reserve except `reserve_groups` |
| edit note | anyone in `reserve_groups`, administrator | |
| an adapter's action | as the action's `requires` says (7.2) | checked by the core before the adapter is called; administrators may run every action |
| create, edit, retire a resource with source `ui` | administrator (server's `admin_groups`) | imported resources are edited only by their import |

Each operation is one SQLite transaction (`BEGIN IMMEDIATE`): check and
write together, so two people pressing "reserve" at once get one
reservation and one refusal. A partial unique index on (resource, holder)
for open reservations is the second line.

Every change appends an **event** (append-only table): what, resource,
reservation, by whom, through which surface (web, api, cli, host, mcp with
the call's identifier, server for `ended`), when, and the reason for a
release (`holder`, `admin`, `ended`). The history of a resource is its
events, including adapter actions (never their secret results) and where a
target's mismatch with the register begins and ends (7.3).

### 3.4 Link templates

A link's `url` is a `minijinja` template over `id`, `kind`, `name`,
`labels`, `attributes`; values are inserted percent-encoded, so a label
cannot break out of its query parameter. A template that does not parse
refuses the import. The result must be an `http` or `https` URL; a link
that does not render, or renders to another URL, is not shown, and every
import lists it in its plan (the definition keeps it as given). Example:
`https://grafana.example.org/d/node?var-instance={{ id }}.example.org`.
Server-wide templates per kind (`[links.<kind>]` in the configuration)
apply to every resource of that kind.

A `status.query` and a `status.facts` query (section 9) are templates of
another kind: values are inserted escaped for a PromQL string (backslash,
double quote, newline), never percent-encoded. The escape is the one of a
double-quoted string; every other control character becomes `\xHH`, and a
value with `'` or `` ` `` is not inserted at all (no escape of one string
kind holds in another): the query is not sent and the status is `unknown`.

## 4. Import from provisioning

The provisioning model knows the machines, their hardware, who may use
them and what runs on them; place should not be told twice. The site's
provisioning renders one JSON file per source and runs `place import`
(or `PUT /api/v1/import/<source>`) with it.

```json
{
  "schema_version": 1,
  "source": "provisioning",
  "resources": [
    {
      "id": "ws01",
      "kind": "workstation",
      "name": "Workstation 01",
      "labels": {"room": "r101"},
      "attributes": {"cpu": "16 cores", "memory_gib": 128, "gpus": ["GPU model A"]},
      "links": [{"title": "Dashboard", "url": "https://grafana.example.org/d/node?var-host={{ id }}"}],
      "status": {"query": "up{instance=\"{{ id }}.example.org:9100\"}"},
      "reserve_groups": ["ws-users"],
      "admin_groups": ["ws-admins"],
      "capacity": 1,
      "capabilities": {
        "notice": {"mode": "warn"},
        "dcv": {"host": "ws01.example.org", "sessions": ["gnome-classic", "kde"], "accounts": ["shared01"]}
      }
    },
    {
      "id": "rt03",
      "kind": "realtime-host",
      "reserve_groups": ["rt-users"],
      "capabilities": {"notice": {"mode": "enforce"}}
    },
    {"id": "drill1", "kind": "tool", "reserve_groups": ["workshop"]}
  ]
}
```

- **Declarative.** The file is the whole set of resources of that source.
  A resource in the file is created or updated; a resource of that source
  not in the file is retired. Resources of other sources and of `ui` are
  not touched. An `id` that belongs to another source is refused (the
  whole import, naming the id).
- **Retired, not deleted.** A retired resource keeps its open reservations
  until they are released (the holder is shown that it is retired) and
  takes no new one. Its history stays. Coming back in a later import
  un-retires it.
- **All or nothing.** The import is checked first (schema, charsets,
  templates, a capability that is neither `notice` nor a configured
  adapter, capability settings against their schema), then applied in one
  transaction. `place import --check` prints the difference (created,
  changed fields, retired) and applies nothing.
- Unknown fields are refused, not ignored: a typo in `reserve_groups`
  would otherwise make a resource unreservable silently.
- Parsed with `serde` / `serde_json` into typed structs
  (`deny_unknown_fields`); adapter settings with `jsonschema`. The file is
  JSON because provisioning tools render JSON without help; the
  configuration stays TOML (conventions).

Virtual resources (a drill, an instrument) are created with source `ui` in
the web UI or by `place resource add`, with the same fields.

## 5. Identity and the trust boundary

place has no login. It learns who is calling in exactly one way per
entrance; each entrance has its own listener or credential, so that one
entrance's credentials cannot be presented at another.

| Entrance | Listener (default) | Who it is | Trusted for |
|---|---|---|---|
| web UI and HTTP API | TCP `127.0.0.1:8470` | the auth proxy's headers, only from `trusted_proxies` | person and groups |
| tokens | the same listener | `Authorization: Bearer` | a token's owner and scope (5.3) |
| command line on the server | Unix socket `/run/p-lace/place.sock`, mode 0666 | `SO_PEERCRED` uid → login; groups from NSS | person and groups |
| agents | TCP `mcp_listen`, off by default, a loopback address only | the signed call (section 6) | the person, verified; the delegation's groups, at a site at stage 3 |

### 5.1 The auth proxy

A reverse proxy in front of place authenticates the browser (with the
site's identity provider; that is the proxy's business) and adds headers:
`user_header` (default `Remote-User`, the login), `groups_header`
(`Remote-Groups`, comma-separated), `name_header` (`Remote-Name`),
`email_header` (`Remote-Email`). These are the names forward-auth gates
commonly use; each is configurable. Every request states the person
again: place takes the display name and mail from that request, so a
request without a name header clears the stored name and one with another
name replaces it. The proxy sends all four on every request, or only the
login and the groups (then holders are shown by login).

**The trust boundary is the TCP peer.** place accepts identity headers
only on a connection whose peer address is in `trusted_proxies`
(addresses or prefixes; default `127.0.0.1/32`, `::1/128`). From any other
peer, a request that carries one of the identity headers is refused with
400 and logged at warning: a misconfigured proxy or a direct caller shows
up at once instead of being treated as anonymous. place never reads
`X-Forwarded-For` for this decision.

- The proxy **must remove** these headers from the client's request before
  adding its own. If it does not, anyone who reaches the proxy is anyone.
  This is the proxy's configuration, and the documentation gives it for
  the common proxies; place cannot check it.
- The groups are taken as asserted, at each request. Removing a person
  from a group takes effect at their next request. A group whose name the
  register cannot carry is left out, on this path as on the Unix socket.
- A login with no groups is a person in no group: they see the register
  and may reserve nothing.
- Without a login header from a trusted peer, the API answers 401 and the
  UI a page that says the proxy sent no identity. An empty login header is
  no login header.
- A repeated login, groups, name or mail header, or a login, name or mail
  value with a control character or bidirectional mark, is refused with
  400, like an identity header from an untrusted peer.

### 5.2 The Unix socket

For the command line on the server itself (`place` with no `--server`).
`tokio::net::UnixStream::peer_cred` gives the uid; the login is its passwd
name, the groups those of the account database (`p_ermit::peer`). Root is
an administrator. Every local account may connect; identity is the
kernel's (p-layer's shape).

If the groups of the calling account cannot be read (the account database
or the directory service does not answer), the request is refused as
unavailable to decide, with a message saying so; it is never answered as
if the person were in no group. The listener answers it with 503, the
command line with exit 1. A group whose name the register cannot carry is
left out
([`a-group-lookup-that-fails-refuses-the-request`](adr/a-group-lookup-that-fails-refuses-the-request.md)).

The socket takes the kernel's identity only: a request on it with an
`Authorization` header or any identity header is refused (400). On the
TCP listener identity headers together with a bearer token are refused
(400).

### 5.3 Tokens

A token is for what has no browser. Stored as SHA-256 (`sha2`) of 32
random bytes (`getrandom`), shown once, compared in constant time
(`subtle`); each has an optional end; `place token create|list|revoke`.

| Scope | Made by | May |
|---|---|---|
| `read` | administrator | every `GET` of the API: scripts, lifecycle tooling on a controller |
| `host:<resource>` | administrator, or provisioning through `place token create --host <id>` | read the notice and `busy` of that one resource; reserve for the login the request names and release only where that login is the holder, on **that resource only**. It is never an administrator, whatever groups the request names; those groups count for `reserve_groups` only (8.4) |
| `person` | a person for themselves, in the web UI or on the local socket | the API as that person; never the token, import and resource-administration routes. A person token never satisfies `admin_groups`. For `reserve_groups` and an action's `requires` it uses the person's cached groups (5.4) if they were asserted at most `token_groups_max_age` ago (default 7 days); older, it acts as a person in no group. `place token list` shows "groups as of" |

The auth proxy must let requests with `Authorization: Bearer place_...`
through to place without its own login. That is proxy configuration; a
site that will not do it lets hosts and scripts reach the listener
directly.

### 5.4 Persons

place keeps a row per person it has seen: login, display name, mail,
groups as last asserted, last seen. Only the proxy and the local socket
assert groups into it. It is a cache for display and for picking sharees,
and a source of rights in exactly two named cases, each bounded by
`token_groups_max_age`: the groups a person token acts with (5.3), and the
new holder's groups at a hand-over (3.3)
([`tokens-never-administer-and-cached-groups-expire`](adr/tokens-never-administer-and-cached-groups-expire.md)).
Everywhere else rights come from the current request's identity. A new
holder whose groups are older, or were never asserted, is refused with a
message that they must visit once. A person no proxy and no host ever
asserted cannot be a sharee or a new holder.

### 5.5 What place trusts, and what it is trusted for

| Party | Trusted for | Taken over, it can |
|---|---|---|
| the auth proxy | who a browser user is, and their groups | act as any person |
| a host, by its `host:` token | who its calling local user is, and their groups, for its own resource only | reserve and release its own resource as any login it names. That is all a host's root could do anyway; root on a host can do anything on that host |
| place, for hosts with `notice` | who holds them | write any notice; under `enforce`, deny login to accounts that are not exempt. It cannot let anyone in: the gate only adds a denial on top of the host's own PAM stack. It has no credential on those hosts |
| place, for DCV hosts | nothing new: it holds the seat protocol's manager account | claim and release seats on every DCV host (as dcv-manager can today) |
| place, for lifecycle tooling | whether to wait | make it wait, or let it go ahead |
| adapters | doing what their `describe` says | whatever their own credentials allow. They run as the server's account; the configuration names them, never the import or a user |

## 6. MCP, through the approval system

Agents reach place as a **service** of the approval system
([`doc/approvals.md`](../../doc/approvals.md)), exactly as p-robe's
service: MCP over HTTP at `POST /mcp`, stateless, the signed call in the
tool call's `_meta` (`procession/call`, `procession/call_sig`), the tool's
arguments equal to the signed call, nothing done without an approval from
the agent's person and, from stage 2, the broker's clearance
([`signed-call-rides-in-the-mcp-tool-call`](../../doc/adr/signed-call-rides-in-the-mcp-tool-call.md)).
The service name in a call is `place`. place does not implement that
exchange itself: the service side (checking approval and clearance, used
identifiers on disk, the request to the broker) is the code `probe serve`
uses, which belongs in `p-act` behind a feature so that both services
share it. place adds its tool table and its ratings.

Agents reach `mcp_listen` through the TLS-ending proxy that people
already need, which forwards one path to it and adds nothing place reads
([`agent-entrance-only-from-stage-3`](adr/agent-entrance-only-from-stage-3.md)).
**The agent entrance takes identity only from the signed call, never from
a header**, and `trusted_proxies` does not apply to it. `mcp_listen` is
empty or a loopback address with a port.

Why the approval system and not a token: an agent has no identity of its
own and no account (R2); its person must answer for what it does (R1). A
token in a sandbox would be a person's whole power with nobody asked.

**Who the agent acts for.** The core hands place a `Caller { person,
groups }` read from the agent's certificate, at `rate` and at `perform`
([`a-service-rates-with-the-caller-and-again-before-perform`](../../doc/adr/a-service-rates-with-the-caller-and-again-before-perform.md)).
At `rate` both are a claim: place may rate by them. At `perform` the
person is verified. The groups are the delegation's (`groups@procession`
in the certificate inside the call's signature, `approval-formats.md`
3.1), and **they are true membership only under a verified clearance of
stage 3**, where the broker refuses a delegation that names a group the
person is not in (R10): a delegation can only narrow. Under the local
approver and in stage 2 they are what the person's own pledge wrote, and
place grants nothing by them. place therefore switches its agent entrance
on only at a site at stage 3, and the entrance is built on the broker
form, not on the local approver
([`agent-entrance-only-from-stage-3`](adr/agent-entrance-only-from-stage-3.md)).
How place learns that the site is at stage 3 is not decided. place then
applies its own rules (3.3) to that person and those groups, as for any
other caller.

The MCP layer is the approval system's shared listener and service core,
`p_act::service` (features `service` and `service-http` in
`crates/p-act/Cargo.toml`), which implements that exchange for every
service: the same limits, the same reading of `_meta`, the same result
shape. place supplies one implementation of its trait `Actions`
(`crates/p-act/src/service/core.rs`): the service name `place`, the
catalogue (each tool's schema, worst-case rating and outside-text mark),
`arguments_ok`, `rate` and `perform`.

### 6.1 Tools and ratings

Ratings per `doc/approvals.md` R4: exposure, damage, disruption, the
worst case for the concrete parameters; the rule for the concrete case is
data, not code.

Core tools:

| Tool | Arguments | Exposure | Damage | Disruption |
|---|---|---|---|---|
| `place_list` | filters (kind, label, state, mine) | `open` | `none` | `none` |
| `place_who` | `resource` | `open` | `none` | `none` |
| `place_reserve` | `resource`, `purpose`, optional `until` | `open` | `recoverable` | `none` |
| `place_extend` | `resource`, `until` or none | `open` | `recoverable` | `none` |
| `place_release` | `resource`, `holder` | see below | | |

Every tool carries the outside-text mark, the boolean `_meta` member
`procession/host_text`
([`pact-offers-a-plan-tool-of-its-own`](../../doc/adr/pact-offers-a-plan-tool-of-its-own.md)),
signed in the request; it marks an answer that can carry text the service
did not write (`ToolSpec::host_text` in
`crates/p-act/src/service/catalogue.rs`). Every tool that returns text
other people wrote (a purpose, a note, a display name: `place_list`,
`place_who` and any other) is marked `true`, and every string of its
answer reaches the model escaped.

`place_release` names the holder explicitly, so that the person's dialog
says whose reservation ends (R9):

| Case | Exposure | Damage | Disruption |
|---|---|---|---|
| `holder` is the person; no adapter reports the resource `in_use` (7.2) | `open` | `recoverable` | `none` |
| `holder` is the person; an adapter reports it `in_use` | `open` | `lasting` | `outage` |
| `holder` is someone else | `open` | `lasting` | `outage` |

Adapter tools are generated from `describe` (7.2): one tool per action,
named `place_<capability>_<action>`; the mapping is spaces to `_` only, so
`-` stays (`place_dcv_connect-new`). An action whose words are not valid
action words (`[a-z][a-z0-9-]*`), or whose tool name is the same as
another's, is not offered, and place logs it. Its rating is the one the
action declares. A parameter with choices from the register (7.2) is
offered as a string whose description says that the values come from the
resource; `rate` and `perform` refuse another value, which they see from
the register alone. An action whose result is `secret-url` is not offered as
a tool: a connect link is a bearer secret and does not belong in a
model's context. The parameters of a call are a list of strings,
`resource` first. An adapter action's parameters are offered over MCP
only if the adapter lists them in order (`params_order`, 7.2), every one
flattens to a string (text, enum, number, bool, timestamp), and there are
no nested or array parameters; otherwise the action is not offered to
agents. The tool list is fixed when the server starts: a SIGHUP that
changes the adapters does not reach agents until restart; place logs
that, and a call for a tool whose adapter is gone ends `unavailable`.

Exposure of the core tools is `open`: who holds what is shown to every
person who may see the register. With the default automatic ceiling
(`open`, `none`, `none`) listing is automatic and every change is asked;
a person can let an agent reserve and extend unasked by raising damage to
`recoverable`, and nothing else.

**Releasing someone else's reservation** is rated at the top of two
scales, so it is never automatic: the person is asked, with a presence
check, and signs with their confirmed approval key (R4). place then
requires that person to be an administrator of the resource, by the
delegation's groups; otherwise the outcome is `refused` and nothing is
asked of anyone else: `rate` refuses the release of another's
reservation by a non-administrator with `NotAllowed`, before anybody is
asked
([`agent-entrance-only-from-stage-3`](adr/agent-entrance-only-from-stage-3.md)).
`rate` runs for a caller nobody has verified, so its refusal may reveal
only what place rates `open`. `perform` checks the groups again in
place's own transaction. The approval is the agent's person's, not the
holder's: a request to another person is not part of the approval system
yet (`doc/approvals.md`, section 9). When it is, this case becomes a
request to the holder, with the administrator's approval as the path for a
holder who is gone. The event records the call's identifier.

Not offered to agents: share, hand over, adopt, note, import, resource
administration, tokens, and adapter actions with secret results.

A call's parameter is at most 512 bytes (`MAX_PARAM_BYTES` in
`crates/p-act/src/call.rs`). Over MCP a purpose is therefore 200
characters or 512 bytes, whichever is less; other entrances keep 200
characters
([`agent-tools-carry-flat-positional-parameters`](adr/agent-tools-carry-flat-positional-parameters.md)).

What an agent learns of a call is one outcome of a closed list
([`agent-learns-a-coarse-outcome`](../../doc/adr/agent-learns-a-coarse-outcome.md)):
`done`, `declined`, `expired`, `refused` with `not-allowed`, `invalid` or
`try-later`, `unavailable` (certainly nothing was started) and `failed`
(started, no result). A call that was approved and carried out is `done`,
with an `rc` (`Outcome::Done` in `crates/p-act/src/service/outcome.rs`);
`isError` is true for every outcome but `done` with `rc` 0.

The core rates a call again immediately before `perform`, with the same
caller, and performs nothing if the rating rose above the approved one:
`refused` with `try-later`, exact code `rating-rose` (`Service::decide` in
`crates/p-act/src/service/core.rs`;
[`a-service-rates-with-the-caller-and-again-before-perform`](../../doc/adr/a-service-rates-with-the-caller-and-again-before-perform.md)).
`rate` waits on nothing outside the process: it calls no adapter, and
what it does not know, such as an adapter's `in_use`, it rates at the
tool's worst case.

## 7. The adapter contract

### 7.1 Executables

An adapter is an executable, in any language, that the core runs once per
question with JSON on standard input, JSON on standard output, an exit
code and a time limit. The precedents are monitoring plugins (Nagios and
its successors: a program, an exit code with a fixed meaning, a
documented output) and git hooks (a program at a known place, input on
stdin, the exit code decides). It is chosen because of:

- **any language**: a site writes an adapter for its instrument booking
  system in a shell script or Python, without touching Rust;
- **crash isolation**: an adapter that hangs is killed at its time limit;
  one that panics or leaks takes nothing of the server with it;
- **no rebuild**: a new capability is a file and a few lines of
  configuration, not a release of place.

The cost is a process per call (milliseconds), which the call rates here
(changes, a click, a status refresh) bear easily. The alternatives are in
"Rejected alternatives".

The crate `p-lace-adapter` is the contract's wire format as code, shared by
the core, by the dummy adapter the tests run against and by any adapter
written in Rust; a program in another language reads and writes the same
JSON, or uses the crate through the Python package of
[`crates/p-ermit-py/SPEC.md`](../p-ermit-py/SPEC.md).
The first adapter for a real target, `dcv` (section 10), lives in
fundament and uses this contract and nothing else; a site may replace it
with its own program.

### 7.2 Calls

The configuration binds a capability to a command:

```toml
[adapters.dcv]
command = ["/usr/local/bin/dcv-adapter"]   # wherever the site installs it
timeout = "60s"
```

The core runs `command` with one more argument, the verb, and writes one
JSON object to stdin; every object in and out has `schema_version`, and
every input carries `config`: the other keys of the adapter's
configuration table. Process handling with `tokio::process` (own process
group, killed with the group at the time limit, `kill_on_drop`); stdout
limited to 1 MiB, stderr kept (64 KiB) for the log and for a row that waits
or differs (7.3). The time limit is for the process: what it wrote before it
ended is read whole, however late the core gets to it. A process it left
behind that holds one of these pipes open has 500 ms to close it; then the
group is killed, and what is written after that is no part of the answer.

| Verb | stdin | stdout |
|---|---|---|
| `describe` | `{}` | the adapter's description (below) |
| `status` | `resource` (with this capability's settings), its open `reservations`, `applied` | `{"fields": {...}, "in_use": bool, "foreign_holder": login or null, "differs": text or null}` |
| `act` | `resource`, `reservations`, `action`, `params`, `caller` (login, name, mail, groups) | `{"result": ...}` per the action's `result` kind, optional `reservation_logins` |
| `reconcile` | `resource`, its open `reservations`, `applied` | `{}` |

`reservations` are the open ones now. `applied`, in the same form, is what
the register held open since the adapter was last in step with it (7.3). It
is a list and no map by `id`: a hand-over keeps the identifier, so a
reservation whose holder changed meanwhile is in it once per holder. It is
`null` only where the core holds none: a `status` of a resource and adapter
with no row yet, or a row an earlier version left so. `reconcile` is not
told which changes came between.

A `status` answer always has `differs`: `null` when the target is as the
call's `reservations` ask, as far as this adapter is concerned, else a text
saying how ("seat still held by anna, who released ws07"), at most 500
characters of which are kept. Drift stays `foreign_holder` (10.3), not
`differs`: what neither `reservations` nor `applied` names on the target is
not the adapter's to change, and a person decides it (adopt or stop).

Exit codes: 0 done; 1 refused (stdout `{"message": ...}`, shown to the
caller as the reason); exit 1 without it is a failure; 2 the adapter cannot
reach its target now (retry); anything else, a signal or the time limit:
failed. On `reconcile`, 0 says the target is as `reservations` ask, as far
as the adapter may make it, and 1 that it will not make it so. Non-JSON
output on exit 0 is a failure
([`a-crash-of-an-adapter-is-a-failure-not-a-refusal`](../../doc/adr/a-crash-of-an-adapter-is-a-failure-not-a-refusal.md)).

Every key and string an adapter writes keeps the text rule of
`p_ermit::text`. The answer writer of `p-lace-adapter` writes nothing when
one breaks it: the adapter escapes text it did not write (a host's message,
a session name) itself. The core is the second line and does not rely on
that: a message, a status value, a `differs` or a text result that breaks the
rule is shown escaped, a URL that breaks it or is not `http` or `https` fails the
answer, and a `describe` that breaks it leaves the adapter broken.

As built, where the table says no more:

- `applied` is sent as it was stored: a person's name or mail in it is of
  that time.
- An action's name is lower-case words `[a-z][a-z0-9-]*` separated by
  single spaces; a status field's name may also hold `_`. At most 64
  fields and 64 actions, names of 64 characters, titles of 100, a
  `confirm` of 500. An input is at most 4 MiB.
- The accounts of `reservation_logins` go to the caller's own reservation,
  else to the one shared with the caller, else to the resource's only one,
  at most 32 to a reservation. If there is no such one, the action has run
  and ends `adapter-failed`.
- Every `act` that reached the adapter is an event of the resource: the
  capability, the action and how it ended, never parameters or result.
- A page or a list waits at most 5 s for `status` calls and shows `unknown`
  past that; the call goes on and a later read has its answer.
- While an adapter is not described, a resource keeps its settings of that
  capability as they are, and new or changed ones are refused.
`describe` declares:

```json
{"schema_version": 1, "capability": "dcv",
 "settings": {"type": "object", "properties": {"host": {"type": "string"}}, "required": ["host"]},
 "status": [{"name": "desktop", "title": "Desktop running", "type": "bool"},
            {"name": "seat_holder", "title": "Seat held on host by", "type": "text"}],
 "actions": [{"name": "connect", "title": "Connect (new link)", "requires": "holder-or-sharee",
              "params": {"type": "object", "properties": {}}, "result": "secret-url",
              "rating": {"exposure": "secret", "damage": "none", "disruption": "none"}}],
 "events": ["released", "handed-over"]}
```

- `settings`: JSON Schema for the capability's settings on a resource,
  checked at import (`jsonschema`).
- `status`: fields with a type (`text`, `bool`, `number`, `timestamp`,
  `url`, `enum` with values); the UI shows them as a panel. In a `status`
  answer, `in_use` feeds the release rating (6.1) and the hand-over
  confirmation; `foreign_holder` is drift (10.3).
- `actions`: name, title, `requires` (`holder`, `holder-or-sharee`,
  `reserve-group`, `admin`), a JSON Schema for the parameters (the UI
  builds a form from it; enums become choices), `result` (`none`, `text`,
  `url`, `secret-url`), a `rating` for MCP, optionally `confirm` (a
  text the UI shows before running it), and optionally `params_order`:
  the names of the parameters, in the order a flat list of strings
  carries them, never the member order of the JSON object. An action
  without it is not offered over MCP. Optionally `choices` (below).
- `events`: the changes after which the adapter asks to be reconciled:
  `reserved` (also `adopt`), `released` (every release, an expiry too),
  `handed-over`.

The core checks `requires` and validates `params` against the schema and
the choices before it calls `act`; the adapter checks again what it
relies on. A
`secret-url` result goes to the caller only: never stored, never logged,
never in an event, never over MCP. The UI opens a `url` or `secret-url`
in a new window, or copies it.

**Choices from the register**
([`an-actions-choices-come-from-the-register`](../../doc/adr/an-actions-choices-come-from-the-register.md)).
One `describe` holds one schema for every resource and caller. An action
may therefore name in `choices`, for a parameter of type `string`, the
sources whose values, joined in order and without repeats, are the only
values the parameter may take:

```json
{"name": "start", "title": "Start desktop", "requires": "holder-or-sharee",
 "params": {"type": "object",
            "properties": {"session": {"type": "string"}, "as": {"type": "string"}},
            "required": ["as"]},
 "choices": {"session": [{"from": "settings", "pointer": "/sessions"}],
             "as": [{"from": "holder"}, {"from": "settings", "pointer": "/accounts"}]},
 "result": "none", "params_order": ["as", "session"],
 "rating": {"exposure": "internal", "damage": "recoverable", "disruption": "brief"}}
```

| `from` | Values |
|---|---|
| `settings` | the array of strings at the JSON pointer `pointer` in the resource's settings of this capability; nothing if it is absent or not an array of strings |
| `holder` | the login of the holder of the reservation the action concerns |
| `caller` | the caller's login |

The reservation an action concerns is the one the accounts of
`reservation_logins` go to: the caller's own, else the one shared with
the caller, else the resource's only one; with none, `holder` gives
nothing.

- A `describe` is refused (the adapter shown as broken) if `choices` names
  a parameter that is not a property of type `string`, a source that is
  not in the table or has a member it does not take, a pointer that is not
  a JSON pointer or breaks the text rule, or more than 64 sources for one
  parameter.
- The core resolves the choices when it builds a panel for a viewer and
  again before it calls `act`, in the transaction that checks `requires`
  and reads what the adapter is sent. A value outside them is refused as
  `invalid` before the adapter runs, as a value that breaks the schema is;
  the schema holds beside them.
- With no choice left the parameter cannot be given: if it is required,
  the action is shown without a button and refused when called.
- The settings schema an adapter declares should make a pointed-to array
  an array of strings, so that an import with something else is refused
  and not seen first as an empty choice.
- The adapter's second check, `check_params` of `p-lace-adapter` and of
  the Python package, takes the call and runs the same resolver on its
  resource, reservations and caller.

`describe` is read at start and on `SIGHUP` (which reads the `[adapters]`
tables of the settings again and nothing else). An adapter whose `describe`
fails is shown as broken and its actions disappear; the rest of the
server runs.

### 7.3 Reconciling with the register

The register is the one truth: a reservation is never rolled back or held
up because an adapter failed. What an adapter could do about it stands
beside it, in one row per resource and adapter
([`place-reconciles-a-resource-with-the-register`](../../doc/adr/place-reconciles-a-resource-with-the-register.md)):

| Member | Meaning |
|---|---|
| `resource`, `adapter` | the key; one row, never more |
| `applied` | what the register held open since the adapter was last in step, as a call sends it |
| `came` | what the register held open since the running try read it |
| `generation`, `wanted` | `generation` counts the changes the adapter asked for; `wanted` is the one it was last in step with |
| `state` | `in-step`, `pending` (a change waits), `differs` (the target was found not as the register asks) |
| `since` | when the row left `in-step` |
| `tries`, `next_at` | backoff from 5 s to 5 min, up to `adapter_retries` (default 5) |
| `reason`, `error`, `log` | how the target differs; how the last try ended; the adapter's standard error of it, for administrators only |

A change the adapter asks for (`events`, 7.2) raises `generation`, makes the
row `pending` (one that `differs` stays so), due at once with `tries` 0, in
the transaction of the change, so nothing is lost while the server stops or
an adapter is broken. Every other change of the reservations (one it does
not ask for, an end moved, sharees, accounts an action records) moves
`applied` while the row is `in-step` and calls nothing. Nothing is ordered
and nothing is held back: the next try sends the register of that moment.

While a row is not `in-step`, every change, asked for or not, adds the
reservations open after it to `applied` and `came`, so that `reconcile` can
still tell what the register had from what it never had, also for a
reservation made and ended meanwhile. There is one entry per reservation and
holder, as it stood last, with every sharee and account it had meanwhile:
nothing named is dropped before the next exit 0 or match.

A row that does not exist yet (a capability added to a resource that is
already held, an adapter newly configured) is made at the next change of the
reservations and starts `in-step` with `applied` the reservations open
before that change, never `null`.

A worker tries the rows that are due:

1. It reads the open reservations and the row's `generation` in one
   transaction and calls `reconcile` with them and `applied`.
2. Exit 0: `applied` is what was sent and what came while the try ran, and
   the row is `in-step`; if a change the adapter asks for came meanwhile, it
   stays `pending`, due at once.
3. Exit 2 or a failure (7.2) while tries are left: tried again after the
   next delay.
4. A refusal, or the last try: `status` is called with the same two states.
   If its `differs` is `null`, the row closes as in 2. If it is a text, or
   `status` gives no answer, the row `differs`, with that text or how
   `status` failed as `reason`, and is tried every 5 minutes without end,
   each time `reconcile` and, unless that ends with 0, `status`.

A change the adapter asks for makes a row that `differs` due at once, with
all its tries and the delays from the first. An administrator of the
resource may have a `pending` or `differs` row tried at once ("Try now").
Nobody closes a row by hand: it closes when the target is as the register
asks.

The history records `differs` when a row begins to differ (the adapter, the
reason, the call's error; once per mismatch) and `matches` when a row closes
through `status` ("found by status" and the call's error) or when one that
differed closes by exit 0 ("by the adapter"). The kind `needs-attention`
is no longer written; recorded events of it stay.

A call can reach an adapter twice (the server stopped between its answer and
the row's write). An `act` and a `reconcile` of one adapter and resource
never run at once. A try cut off by a stop of the server counts as none.
When the adapter leaves the configuration or the resource loses the
capability, the row is removed and nothing is recorded.

As built:

- Nothing bounds `applied` while a row stays out of step. A call's input is
  at most 4 MiB (7.2), which some thousand reservations made while one row
  differs would pass.
- A change while the adapter is not described counts as one it asks for. An
  adapter that turns out to ask for none is not called.
- A database of the version with an outbox is migrated: a resource and
  adapter with rows waiting becomes one `pending` row whose `applied` is the
  reservation before the oldest of them; every other becomes an `in-step`
  row whose `applied` is its open reservations.
- A database of the version whose rows did not gather is migrated: its rows
  keep their `applied` as it is, and gather from the next change on.

What an adapter author guarantees:

1. `reconcile` makes the target as `reservations` ask from whatever it finds
   there. It relies on no earlier call having reached it and on no order of
   changes.
2. It changes only what `reservations` or `applied` names. What neither
   names it leaves and reports as `foreign_holder`.
3. The same call twice leaves the target as once.
4. It ends with 0 only when the target is as asked, as far as it may make it.
5. `status` answers `differs` against the same two states: `null` exactly
   when a `reconcile` with them would have nothing to do.

`status` is called when a resource page is opened and for the list at most
every `status_cache` seconds (default 15), at most `adapter_parallel`
calls at once (default 8); in step 4 it is called at once, past that cache.

### 7.4 What the UI, the API and MCP make of it

For each capability of a resource, the resource page shows a panel: the
status fields with their titles and types, and one button per action the
viewer may run (by `requires`); an action with parameters opens a form
built from its schema, in which a parameter with choices from the
register (7.2) is a choice, as an `enum` is, and one that has none has no
input, or leaves the action without a button where it is required; a
`confirm` text is asked first; the result is shown, opened or copied by
its kind. A panel of the API gives the choices per parameter in the
action's `choices`. Over MCP such a parameter stays a string, the tool's
description says that its values come from the resource, and `rate` and
`perform` check them (6.1). The same action is
`POST /api/v1/resources/<id>/actions/<capability>/<action>` and, unless
its result is secret, the MCP tool `place_<capability>_<action>`. Nothing
in the core, the templates or the API names a capability other than
`notice`.

As built: the pages, the API and `place act`; the MCP tool is phase 4. A
URL result is shown as text to copy with a link that opens it in a new
window. The administration page lists to the server's administrators the
adapters (a broken one with the reason and its standard error), the drift
and the resources that differ. Every resource that differs is listed, here
and by `state=differs`, retired ones included: when the release of its last
holder differs, no other list would show it. Drift of a retired resource is
listed only to whoever still holds it, as before; of another retired one the
administration page shows only that it differs.

A panel shows everyone who sees the resource where the capability stands
(7.3): `pending` as "Not yet in step since ...", with the tries and the last
error; `differs` as "Differs from the register since ...: <reason>", with the
error of the last call and the time of the next try. Administrators of the
resource also see the standard error of that try and have "Try now". The
list marks a card that differs. In the API a panel has this as `sync`
(`state`, `since`, `tries`, `next_at`, `reason`, `error`, and `log` for
administrators); `place show` prints it.

## 8. `notice`: the host knows who holds it

`notice` is built in, not an adapter: there is nothing for an adapter to
do on the server. The host pulls, so the server's part is a read model
(what a host should show) and the host's part is `place host ...`.

### 8.1 How the host learns: pull

`place host sync` runs on the host as a systemd service, polls
`GET /api/v1/resources/<id>/notice` every `poll` seconds (default 30)
with its `host:<id>` token from `token_file` (0600 root), sends
`If-None-Match` with the last ETag while the copy is still the one that
tag is for, and writes `/run/place/reservation.json` atomically (a temp
file of its own in the same directory, `0644 root:root`, rename) with
the time of the last successful fetch, also on `304`. `claim` and
`unclaim` on the host write the same file, with no lock between them and
the service. The answer is read strictly (a repeated key refused), must be
a `notice` of this resource, and its text must pass the rule for strings
from outside, or nothing is written. The token file is read by the
workspace's rules for secrets (a regular file, 0600, owned by root or the
running user) and never appears in an error.

`host.server` passes the workspace's URL rule before a token is sent:
`https` with a DNS name, or plain `http` only to a strict loopback
literal (`127.x.y.z`, `::1`; not `localhost`). TLS is 1.3 only, and the
host trusts exactly one root, the PEM file `tls_root` (read by the
settings rules; required for an `https` server), and no public roots.

Pull, because:

- the server needs no credential on any host; a push needs an account on
  every host that the server can write through, and a taken-over server
  would hold all of them;
- it heals itself: a host that was off or rebooted (`/run` is a tmpfs),
  or a server that was down, is right again at the next poll, with no
  delivery queue and no reconciliation;
- the host already reaches the server's network; nothing has to reach
  into the host.

The cost is a lag of up to `poll` seconds after a change; the web UI says
so on a resource with `notice`.

The file is a read copy of the register, never a source of truth:

```json
{"schema_version": 1, "resource": "rt03", "fetched_at": "2026-11-19T10:00:00Z",
 "mode": "enforce", "exempt_groups": ["rt-admins"],
 "holders": [{"login": "user1", "name": "User One", "purpose": "latency tests",
              "since": "2026-11-19T08:00:00Z", "until": null}],
 "allowed_logins": ["user1", "user2"]}
```

`allowed_logins` is every holder, every sharee and every login an adapter
added to a reservation (`reservation_logins`, a shared desktop account).
`exempt_groups` are the resource's and the server's `admin_groups` plus
the capability's own `exempt_groups`.

The `notice` capability's settings: `mode`, `warn` (the default) or
`enforce`; `exempt_groups`, a list of group names. Any other key is
refused at create and at import.

**Server down or unreachable:** the file stays as it was and `fetched_at`
ages. After `stale_after` (default 15 minutes) the notice reads "state of
the reservation unknown since ..." where the copy then named a holder and
the login is not one it allows; a stale copy of a free resource prints
nothing. With a stale copy `enforce` falls back to `warn`: a server outage
must not lock people out of hosts. A host whose file was
never written behaves as free. A file whose `fetched_at` is more than
`stale_after` ahead of the host's clock (the clock was stepped back) is
stale in the same way, for the gate, the notice and `busy` alike. The
sync logs one line when it starts failing and one when it recovers, not
one per poll.

### 8.2 At login

PAM through `pam_exec`, reading only the local file:

- **Warn** (session phase), in the PAM service files named in
  `pam_services` (default `sshd` and the services of the greeter that log a
  person in: `gdm-password`, `gdm-fingerprint`, `gdm-smartcard`,
  `gdm-authd`):
  `session optional pam_exec.so stdout quiet /usr/bin/place host notice`.
  For a login not in `allowed_logins` it prints: reserved by NAME (login)
  since ..., until ... or open-ended, purpose. sshd shows PAM info
  messages after login (as for `pam_motd`); GDM shows them on the
  greeter. Because a greeter message is easy to miss, an XDG autostart
  entry (`/etc/xdg/autostart/place-notice.desktop`) runs
  `place host notice --desktop`, which shows the same text as a desktop
  notification (`notify-send` where there is one, else it prints).
  `notice` prints only when a session opens (`PAM_TYPE`, if set, is
  `open_session`), and nothing for a login that is allowed, a free host,
  or a missing or unreadable copy.
- **Enforce** (account phase, only when `mode` is `enforce`), in the same
  files. In `sshd`, and in any named service whose name does not start
  with `gdm-`, one line:
  `account requisite pam_exec.so stdout quiet /usr/bin/place host gate`.
  It exits non-zero (login refused, the holder printed) when the resource
  is held, the file is fresh, `mode` is `enforce`, and `PAM_USER` is not
  root, not in `allowed_logins` and in none of `exempt_groups`. Every
  other case, including a missing, unreadable or stale file, no
  `PAM_USER`, or a group lookup that fails while the file names exempt
  groups, exits 0. A holder whose `until` has passed counts as gone. `stdout` hands the
  printed line to the service that asked; without it `pam_exec` discards
  it. `ssh` shows it to the refused person: as a banner before the
  connection closes, or with keyboard-interactive as the text of a
  request.
- **Enforce in the greeter's services** (names that start with `gdm-`):
  GNOME Shell drops a queued info message of a service when GDM sends its
  own error ("authentication didn't work"), so the gate's line would tell a
  refused person nothing there; GDM sends a PAM *error* message first and
  Shell queues it before its own. Three lines take its place:

  ```
  account [success=2 default=ignore] pam_exec.so quiet /usr/bin/place host gate
  account requisite pam_nologin.so file=/run/place/refused
  account requisite pam_deny.so
  ```

  The gate exits 0 and the other two lines are skipped: the rest of the
  stack runs as it does without place. The gate refuses, or `pam_exec`
  cannot run it, and `pam_nologin` runs: for an account that is not uid 0
  it returns `PAM_AUTH_ERR` and sends the text file as an error message;
  with the file missing, or for uid 0, it returns `PAM_IGNORE`; `pam_deny`
  then refuses, so the refusal never depends on the text file. The gate's
  line has no `stdout`: the info message would be dropped, and kept it
  would show twice. A uid-0 account of another name than `root` is
  refused by the gate and not told why: the text changes who is told,
  never who is refused.

  The gate writes `/run/place/refused` itself, the line it prints without
  its line end, through a temporary file of its own and a rename, just
  before it exits non-zero; a text it cannot write is said to the system
  log and changes nothing about the refusal. The text is not the sync's
  copy: `claim` and `unclaim` write the copy without the sync, and a text
  written beside it could name a former holder. It is the same for every
  refused person (the holders of the copy the gate read), so two refusals at
  the same moment write the same text, or, if the copy changed between
  them, one of two copies that were each current; a reader gets one whole
  text, and the one that is shown can be a former holder only within the
  lag the copy already has (`poll`). `pam_nologin` reads the file and
  nothing else does; whoever can write `/run/place` can write the notice
  (5.5), so the text adds no trust. A text that stays after a refusal is
  shown again only when `pam_exec` cannot run the gate (below), and then it
  may name a former holder; `uninstall` removes it, and `/run` is empty
  after a reboot. GDM does not apply the refusal to a screen unlock.
- **What the default gates, and what passes it.** Under `enforce`, while
  the host's copy is fresh, a new login through a service in
  `pam_services` by an account that is not root, not let in by the
  reservation and in no exempt group is refused: over ssh, and at the
  greeter by password, fingerprint, smart card and (where authd is
  installed) authd. Outside the gate: a session that already runs and the
  unlock of its screen; the console `login`, `su`, `sudo`, `cron` and
  `systemd-user`; the greeter's own session service
  (`gdm-launch-environment`, which logs the login screen in, so that the
  host still shows one while it is reserved) and automatic login
  (`gdm-autologin`); every service not named. Not read, and outside the
  gate until a site names their service in `pam_services`: remote
  desktops that authenticate by a PAM service of their own (DCV, xrdp,
  GNOME Remote Desktop).
- **A fault of the check itself lets the login go on.** With a settings
  file that `gate` cannot use (missing, unreadable, refused for its owner
  or mode, not TOML, a value it cannot take) it exits 0; `notice` then
  reads the copy with the default settings and exits 0. So does either one
  with a command line it does not take. The cause, with the file's path,
  goes to the system log (facility `auth`) and nothing of it to the
  person: `pam_exec` hands the service both output streams. A program that
  cannot be run is not covered: `pam_exec` counts that as a failed command,
  so the `requisite` line then refuses every login on those services.

The names are those of gdm3 of Debian 13 (`gdm-password`, `gdm-fingerprint`,
`gdm-smartcard`) and of authd (`gdm-authd`, Ubuntu); `install` skips a named
service that has no file and says so, so one list serves both. On Debian
`gdm-smartcard` is a link of the alternatives system to one of three
files: `install` and `uninstall` write through a link that stays under
`/etc` and leave it a link, and skip one that leaves it (they say which); after
the alternatives system points the link at another file, `install` is run
again. A host installed by an earlier release gets the stack once: lines of
`install` are replaced, not added to.

Installed into the named PAM service files only, never into a common
stack: `cron`, `sudo`, `su`, `systemd-user` and the console `login` must
not be gated, or a reservation would break a holder's cron jobs or an
administrator's console. The local console is the way in when everything
else is wrong. `place host install` / `uninstall` writes and removes
exactly these lines (each ending in `# p-lace host`; the gate's lines
before the first `account` or `@include` line, the notice line at the
end), the autostart file, the sync unit and `/run/place` through a
`tmpfiles.d` line; the modes of existing files are kept, and `--root DIR`
writes under `DIR` (images, tests). It does not run `systemctl`, write
the sudo rule or the token; provisioning may do the same itself, and
installs the token. `place host uninstall` comes
**before** the program is removed or replaced by a file that cannot run:
while the PAM lines stand without it, every login on the gated services
is refused, root included, and the console is the way back.

### 8.3 Lifecycle gates

Updates, reboots and driver repairs ask: is this resource reserved?

- **On the host** (what a play running over SSH uses):
  `place host busy` reads the local file. Exit 0: free, prints nothing.
  Exit 3: reserved, prints one line, "reserved by NAME (login) since ...:
  purpose". Exit 4: unknown (no file, a stale one, or a file or settings
  it cannot use), prints why; `--fail-open` turns 4 into 0, with why on
  standard error, for callers that must not stall on a dead server. Works
  with the server down.
- **From anywhere**: `place busy <id>` and
  `GET /api/v1/resources/<id>/busy` (a `read` token is enough), the same
  answers, for resources without `notice` and for a controller that asks
  for many (`place busy --label class=rt`).

| Verb | 0 | 1 | 2 | 3 | 4 |
|---|---|---|---|---|---|
| `place busy` | free | refused or failed: the server said no | usage | reserved; for several resources, any of them | unknown: the server cannot be reached |
| `place host busy` | free, or unknown with `--fail-open` | - | usage | reserved | unknown: no copy, a stale one, or a file or settings it cannot use |
| `place host gate` | the login may go on, also for a fault of the check (8.2) | the login is refused, the holder printed | - | - | - |
| `place host notice` | always | - | - | - | - |

For a DCV workstation a lifecycle action asks both: the seat probe of the
seat protocol (is a desktop in use; it keeps asking the host, never
place, seat protocol trap 11) and `place host busy` (is it reserved).

### 8.4 Reserving from the host

A person logged in on a host reserves it from there through the server;
the host never reserves on its own.

- `place reserve [--purpose TEXT] [--until TIME]` and `place release` on a
  host with a `[host]` configuration run `sudo -n /usr/bin/place host
  claim` / `unclaim` (one sudo rule, for the groups that may reserve
  there). The helper runs as root, takes the caller from `SUDO_UID` only
  (argv names no user; `SUDO_USER` must match, as the seat helpers do),
  reads the groups from the account database (a failing lookup refuses,
  5.2), and sends the request with the host token: this resource, this
  login, these groups (`POST` and `DELETE
  /api/v1/resources/<id>/reservations`; a host has no reservation
  identifier to name). The server applies 3.3 to that person as to any
  other, and records the surface `host`. The resource defaults to
  `host.resource` or the short host name; `--holder` is refused on a host
  (administrators use the server). `PLACE_BINARY` overrides the path the
  sudo rule names.
- The provisioning product's own command for claiming a desktop seat, on
  a site with place, calls `place host claim` first and stops if it is
  refused. The seat protocol itself is unchanged.
- **Server unreachable: the claim is refused**, with a message saying so
  and naming the server. A local claim that the register does not know is
  what this rule exists to prevent, and a remote desktop needs the network
  anyway.
- The trust this takes: the server believes the host about who its
  calling user is. Root on the host could name anyone, but only for this
  host's resource, and root there can do anything on it anyway (5.5).
- After a successful claim the helper runs one `sync` at once, so the
  notice is right before the command returns.

## 9. Status sources

A resource's `status.query` is a PromQL instant query (a template, 3.4),
sent to `prometheus_url` with `reqwest`. No sample: `unknown`. A value of
0: `down`. Anything else: `up`. `status.facts` is a map of name → query
whose first sample's value or a named label is shown on the resource page
(dcv-manager's CPU and memory came this way; prefer attributes from the
import where the provisioning model has them). Cached `status_cache`
seconds, a 5-second timeout; Prometheus down shows `unknown` everywhere.

As built:

- A fact is a query (its first sample's value is shown) or
  `{"query": ..., "label": ...}` (its first sample's label of that name).
  At most 16 facts; a value or label is kept to 200 characters.
- An answer counts only as Prometheus gives it: HTTP 200, `status`
  `success`, result type `vector`, each sample `{metric, value}`.
  Anything else, a redirect (never followed), an answer over 64 KiB, or
  no answer within 5 seconds is `unknown`. `NaN` and more than one
  sample of the status query are `unknown`.
- One refresher beside the server asks for every resource with a source
  that is not retired, a round at most every half of `status_cache` (at
  least a second apart), at most 4 queries open at once. A read never
  asks and never waits: it shows what the last answers were, and an answer
  older than `status_cache`, or of a source that has changed since, is
  `unknown`.
- `prometheus_url` follows the workspace URL rule (plain `http` to a
  loopback literal only, `https` to a DNS name, no credentials) and has no
  query string; an `https` one needs `prometheus_tls_root`, the one root
  trusted (TLS 1.3 only, no system roots). No proxy is taken from the
  environment. Empty: no resource has a status and nothing asks.
- The API's resource record has `status` (`up`, `down`, `unknown`) and
  `facts` (name to value, `null` where unknown) only for a resource with
  a source; `place show` and `place list` print them, escaped like all
  outside text. `place --direct` asks nothing: it shows `unknown`.
- The pages show the status on a resource's card and, with the facts, on
  its page, for a resource with a source only and escaped like all outside
  text. A page shows what the server had when it rendered it: a status that
  changes raises no event, so the page shows it at its next refresh.
- A limit: a value is escaped for a PromQL string, not for a regular
  expression, so a template that puts a value into a `=~` or `!~` matcher
  can match more series than meant; such a status can be wrong, and
  nothing is written by it.

Status is shown, never decided on: a `down` resource can be reserved (the
holder may be about to repair it).

## 10. Adapter `dcv`: a desktop on a reserved workstation

The `dcv` adapter lives in fundament, beside the role `dcv_server`, so that
both halves of the seat protocol are in one repository; fundament's service
type for place writes it into place's configuration (`[adapters.dcv]`).
This section states what it is to declare and do against the contract of
section 7. procession holds no DCV code and tests none, and nothing here was
verified against a real DCV host.

### 10.1 The seat protocol, unchanged

The host side is the seat protocol as it stands: the reservation record
on the host, the claim and release helpers for a manager, the token
verifier, the metrics. The `dcv` adapter takes the manager's part in it
and changes nothing: same helper command lines, same outputs, same metric
names, same rule that a seat never expires. It reaches the helpers as the
manager does today, over SSH as the manager's account with a sudo rule
for the two server helpers (Kerberos or a restricted key, as the site has
it), through
the system's OpenSSH client, so the site's `ssh_config`, GSSAPI and known
hosts apply. This is the one path from the
server to hosts, and only to hosts with the `dcv` capability. The paths
and the account the protocol leaves to the site are the adapter's
configuration, with no default that names anything.

The seat record on the host is the seat protocol's fact (who has a
desktop there), not a reservation: the register stays the one source of
truth for who holds the workstation.

### 10.2 What it declares

| Action | requires | params | result | Does |
|---|---|---|---|---|
| `start` | `holder-or-sharee` | `session` (string; choices: the settings at `/sessions`, that is `dcv.sessions`), `as` (string, required; choices: the holder, the settings at `/accounts`) | `none` | `ssh <manager>@<host> sudo -n <claim_helper> --user <login> --duration <token_ttl> --email <mail> --name <name> [--shared-with <mails>] [--session <s>]`; returns `reservation_logins` = `[as]` when `as` is a shared account |
| `connect` | `holder-or-sharee` | none | `secret-url` | the same claim again (the protocol mints a fresh token and keeps the session); the URL built from the helper's `host` and `token` as the protocol states (`#console` in the fragment) |
| `stop` | `holder` | none | `none` | `sudo -n <release_helper>`: the desktop ends, the reservation stays; `confirm` says unsaved work is lost |
| `adopt` | `admin` | none | `none` | shown only on drift; asks the core to adopt (10.3) |

Status fields: `desktop` (bool, a DCV session exists), `session_owner`
(text), `token_expires` (timestamp), `seat_holder` (text: whom the host's
record names). `in_use` is `desktop`. Status is read from the protocol's
metrics in Prometheus (metric names in the configuration), never by a
shell on the host.

It asks for `released` and `handed-over` (`events`). Its `reconcile` reads
the two states (7.2): a seat held by a login that `applied` names and
`reservations` do not (as holder, sharee or reservation login) is released
with the release helper; a seat held by a login of `reservations` is left; a
seat held by a login neither names is drift and left (10.3). So the seat
follows the reservation: a hand-over ends the desktops of the old holder
under the own login of the holder; a desktop under a shared account of the
reservation goes on and passes to the new holder; and the hand-over clears
the sharees, the new holder shares again if wanted
([`a-hand-over-keeps-the-shared-accounts-and-clears-the-sharees`](adr/a-hand-over-keeps-the-shared-accounts-and-clears-the-sharees.md)).
The UI's confirmation says so when `in_use`. The old holder's own desktop is
not passed on, and the new holder starts their own. An unshare calls no
adapter: a desktop a sharee starts runs as the holder or as a shared account
of the reservation (start's `as`), so it stays with the reservation, and the
removed sharee can no longer start or connect. A seat under the removed
sharee's own login, which only a path outside place makes, is then named by
neither state and is drift (10.3). The adapter's `status` answers `differs`
against the same two states.

- The desktop choice is `dcv.sessions` from the import: the provisioning
  model knows which desktops it installs. dcv-manager ran a shell loop
  over SSH to list them, which the protocol's sudo list does not cover.
- `--shared-with` gets the sharees' mails as last asserted (5.4), for the
  protocol's metrics.
- Each `connect` replaces the token on the host, so a link copied earlier
  stops working for new connections; the action's title says "new link".

### 10.3 Drift: a seat held past the register

A seat can be held on the host without a reservation: claimed with an old
seat helper that does not call `place host claim`, or claimed while the
server was down by a path that does not ask it. The adapter reports it as
`foreign_holder`: the seat's user, when neither `reservations` nor
`applied` names that login as a holder, a sharee or a reservation login.
The resource page shows it as drift, and an administrator has two actions:

- **adopt**: the core makes a reservation for that person (the operation
  `adopt` of 3.3, recorded as such), so the register is true again;
- **stop**: the release helper ends the seat.

Nothing happens to a drifted seat by itself: the adapter never releases a
seat the register did not ask for. A `start` for someone else on such a
host fails with the helper's reason (exit 1), which the UI shows.

Nothing of section 10 is in the core or the UI: they show a panel with
four fields and up to four buttons from `describe`.

## 11. Surfaces

### 11.1 HTTP API

JSON, `schema_version` in every body, one record type per object
(`resource`, `reservation`, `event`, `notice`, `status`, `adapter`,
`error`). Under `/api/v1/`:

| Method, path | What |
|---|---|
| `GET resources` | list, filters `kind`, `label`, `state` (`free`, `held`, `mine`, `retired`, `drift`, `differs`, which includes retired ones) |
| `GET resources/<id>` | resource, open reservations, status, each adapter's status |
| `GET resources/<id>/history` | events, oldest first, `?limit=&before=`, with `next_before` |
| `GET resources/<id>/notice`, `.../busy` | section 8 |
| `GET busy?resource=a&resource=b&label=k=v` | `busy` of many at once; a `busy` record (`code` 0 or 3) |
| `POST resources/<id>/reservations` | reserve (with a host token only: `login` and `groups` in the body) |
| `PATCH reservations/<rid>` | exactly one of `until` (a time, or `null` to remove), `share`, `unshare`, `hand_over` |
| `DELETE reservations/<rid>` | release (with a host token only: `login` and `groups` in the body) |
| `DELETE resources/<id>/reservations` | release the caller's own place of that resource (a host, 8.4) |
| `POST resources/<id>/adopt` | adopt (administrators) |
| `PUT resources/<id>/note` | |
| `POST resources/<id>/actions/<capability>/<action>` | an adapter action, generated from `describe`; the body is the parameters, the action's name percent-encoded |
| `POST resources/<id>/adapters/<capability>/retry` | a row that waits or differs is tried at once (administrators, 7.3) |
| `GET adapters` | every adapter's `describe`, for clients that build their own forms |
| `POST resources`, `PUT`/`PATCH`/`DELETE resources/<id>` | virtual resources (source `ui`): create, replace, change members (or `{"retired": false}` alone to bring it back), retire |
| `PUT import/<source>` | section 4; `?check=true` |
| `GET events` | Server-Sent Events: every change, for the UI and scripts; `event: change`, `id:` the event's sequence number, the event record as data; `?since=<seq>` or `Last-Event-ID` resumes, without either only new events; a keep-alive comment every 15 s; a read scope or a person, never a host token |
| `GET`/`POST tokens`, `DELETE tokens/<id>` | a person manages their own person tokens, administrators the others; a token never manages tokens (403) |
| `GET version`, `GET me` | |

Errors: `{"schema_version":1,"error":{"code":"held","message":...}}`, codes
from a closed list (`held`, `full`, `not-allowed`, `retired`,
`unknown-resource`, `unknown-reservation` (a missing or already ended
reservation), `unknown-person` (a sharee or new holder never seen),
`invalid`, `unauthenticated`, `not-found` (no such route), `unavailable`,
`adapter-refused`, `adapter-failed`). Statuses: `invalid` 400,
`unauthenticated` 401, `not-allowed` 403, `unknown-*` and `not-found`
404, `held`, `full` and `retired` 409, `adapter-refused` 422,
`adapter-failed` 502, `unavailable` 503 (a store or a group lookup that
failed; 500 where the request's own task failed), a body too large 413, a
wrong content type 415; 304 for a `notice` with a matching
`If-None-Match`. A query string with an unknown or repeated parameter,
and a body with an unknown member, a repeated key or text that fails the
rule for strings from outside, are 400.

The API writes strings from the register as stored: each passed the rule
for strings from outside when it was written. The command line escapes
what it prints anyway, for a register someone edited by hand; a client of
the API that shows text to a person escapes it too.

Every request other than `GET` carries `Content-Type: application/json`
(a body of `{}` will do), else 415: a page on another site can make a
browser send a cross-site `POST` with a simple content type and the
proxy's cookie, while a cross-site request with `application/json` needs
a preflight, which place never answers
([`changes-need-a-json-content-type`](adr/changes-need-a-json-content-type.md)).

Built on `axum` and `tokio`; SSE with `axum::response::sse`.

### 11.2 Web UI

Server-rendered HTML (`askama`, templates and assets embedded with
`rust-embed`), live through the SSE stream with `htmx` and its SSE
extension (vendored, embedded); no build step for a frontend. htmx is
configured without eval and without inline styles. A change is sent as
JSON with typed members (a time, a list, a number) by a small htmx
extension of place's own (`place-json` in `assets/app.js`); `json-enc` is
not used. A page refreshes its content at every change, its own and
another's, whatever stands in a field, and carries over what the person has
on the page and the server does not: the unsent content of every field, the
focus and the cursor (of a field, a button or a link), a secret that is shown
once and the line of the last refusal
([`pages-refresh-at-every-change-and-keep-the-focus`](adr/pages-refresh-at-every-change-and-keep-the-focus.md)).
A button or a link gets the focus back where exactly one of the new content
is the same, and otherwise the focus goes nowhere.
An action's answer that comes after a refresh has replaced its form is
shown on the new content. A refresh that fails (refused, no answer, an
answer that is not the page) or a stream of changes that breaks leaves the
content as it is and says above it that it may be out of date, until a
refresh succeeds while the stream is there. A stream that comes back
refreshes the page.
If p-layer settles its template question (its SPEC, open decisions) the
other way, place follows p-layer.

- **List**: cards per resource: name, kind, status, holder(s), purpose,
  since/until, note, links, a drift mark, a mark `differs`; filters; "mine" first.
- **Resource**: attributes, links, status facts, reservations with their
  actions (reserve with purpose and optional end, extend, share, hand
  over, release); a panel per capability (7.4); where each
  adapter stands (7.4); history.
- **Administration**: imports, adapters (`describe`, broken ones),
  tokens, virtual resources, drift, resources that differ (7.4), release of
  others' reservations (with a confirmation that names the holder).
- Times in the browser's time zone.

Pages are read with `GET` only: `/` and `/resources` (the list),
`/resources/<id>`, `/admin`, `/assets/...`. Without an identity from the
proxy a page says so (401); a token is not for pages (403). Every change
is an API call sent as JSON (11.1); without JavaScript a page reads but
changes nothing.

Every page carries `Content-Security-Policy: default-src 'none';
script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self';
font-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors
'none'`, `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`,
`Referrer-Policy: same-origin` and `Cache-Control: no-store`; there is no
inline script or style. Assets are served at `/assets/NAME?v=<12 hex of
the SHA-256>` as `public, max-age=31536000, immutable`, without `?v=` as
`no-cache`, with ETag and 304, and need no identity. Text from outside
is shown through the rule for strings from outside (control and
bidirectional characters shown escaped, the text cut) and then HTML
escaping; link URLs are `http(s)` (3.4) with `rel="noopener noreferrer"`.

### 11.3 Command line

```
place list [--kind K] [--label k=v] [--free|--mine|--held|--retired] [--format json]
place show <id> [--history N]
place who <id>
place me
place reserve <id> [--purpose TEXT] [--until TIME|--for DURATION]   # on a host: <id> optional, through place host claim
place extend <id> (--until TIME | --for DURATION | --open-ended) [--holder LOGIN]
place release <id> [--holder LOGIN]         # someone else's: administrators
place share <id> LOGIN... [--holder LOGIN] | place unshare <id> LOGIN... [--holder LOGIN]
place hand-over <id> LOGIN [--holder LOGIN]
place adopt <id> LOGIN [--purpose TEXT] [--until TIME|--for DURATION]
place note <id> TEXT
place act <id> <capability> <action> [--param k=v]...
place busy <id>... | --label k=v
place import FILE [--check]
place resource add|edit ...                 # source ui: members as flags, or --json FILE
place resource retire <id> [--undo]
place token create|list|revoke ...
place serve
place host sync | claim | unclaim | notice [--desktop] | gate | busy [--fail-open] | install | uninstall
```

`clap` (derive); times and durations parsed by `jiff`: `--until` takes
`18:00` (today in the system zone, tomorrow if that has passed),
`2026-11-20T09:00` (system zone) or a time with an offset or `Z`; `--for`
takes digits and `s`, `m`, `h` or `d`. Answers show times in UTC with a
`Z`. `--holder LOGIN` names whose reservation an administrator acts on (a
reservation is addressed by resource and holder). `list` hides retired
resources unless `--retired`; `show` lists the last 10 events unless
`--history` says how many; `resource add|edit` take the members as flags
(`--kind`, `--name`, `--label k=v`, `--reserve-group`, `--admin-group`,
`--capacity`, `--capability NAME=JSON`) or the whole definition with
`--json FILE`, and `edit` also `--unlabel` and `--remove-capability`. On
the server without `--server` the
command line talks to the local socket (`server.socket`, or `--socket`).
`--direct` opens the database itself instead, for the server's account
and root only (the file is 0600); it takes `--database` or
`server.database`. `place serve` runs the socket, the TCP listener if
`listen` is set, and the 30-second sweep, until SIGTERM or Ctrl-C, and
removes its socket on the way out. With `--server URL` (or `server`
in the configuration) to the API with a `person` token from its
`token_file`; on a host with a `[host]` table, `reserve` and `release`
go through `place host claim` / `unclaim`. Exit codes: 0 done, 1 refused
or failed (reason on stderr), 2 usage, 3 and 4 for `busy` (8.3). With
`--format json` the error record goes to standard output.

## 12. Configuration and files

`/etc/p-lace.toml`, every key optional, defaults work for a server on
loopback behind a proxy on the same host (conventions). `toml` + `serde`.
A duration is written as digits and one of `s`, `m`, `h`, `d` (no `1.5h`,
no `1h30m`). The file is owned by root, mode 0644: one that its group or
others can write is refused, and commands that do not run as root (the
desktop notice, `place reserve`) read it, so all must be able to.

```toml
[server]
listen = "127.0.0.1:8470"            # empty: no TCP listener, only the socket
socket = "/run/p-lace/place.sock"
database = "/var/lib/p-lace/place.db"
trusted_proxies = ["127.0.0.1/32", "::1/128"]
user_header = "Remote-User"        # groups_header, name_header, email_header
admin_groups = []
max_until = "90d"
token_groups_max_age = "7d"
mcp_listen = ""                     # off
prometheus_url = ""                 # no status
prometheus_tls_root = ""            # required for an https prometheus_url
adapter_retries = 5
adapter_parallel = 8
status_cache = "15s"

[links.workstation]
dashboard = "https://grafana.example.org/d/node?var-host={{ id }}"

[adapters.dcv]                      # written by fundament's service type
command = ["/usr/local/bin/dcv-adapter"]
timeout = "60s"
ssh_user = ""                       # from here on the adapter's own keys: the seat protocol's manager account
claim_helper = ""
release_helper = ""
reservation_metric = ""
session_metric = ""
token_ttl = "8h"

[host]                              # on a host: read by place host ...
server = ""                         # https://place.example.org
token_file = "/etc/p-lace/host-token"
tls_root = ""                       # /etc/p-lace/root.pem: the site's one root
resource = ""                       # default: the short host name
poll = "30s"
stale_after = "15m"
pam_services = ["sshd", "gdm-password", "gdm-fingerprint", "gdm-smartcard", "gdm-authd"]
```

- Database: SQLite through `rusqlite` (feature `bundled`), WAL mode, one
  writer task, migrations written by hand. Backups are the
  site's (the file, or `place export`); losing it loses the register and
  the history; hosts keep their last copy and fall back to `warn`.
- The server runs as its own account under systemd
  (`contrib/p-lace.service`: `StateDirectory`, `RuntimeDirectory`,
  `ProtectSystem=strict`, `NoNewPrivileges`). Of the hosts it holds only
  the seat protocol's manager credentials, for the `dcv` adapter.
- On a host: the binary, `contrib/p-lace-host.service` for the sync
  (write access to `/run/place` only, the token readable by it), the host
  token (0600 root), the sudo rule for `claim` / `unclaim`, the PAM lines,
  the autostart file, `tmpfiles.d` for `/run/place`.
- Logging: `tracing` to the journal.
- The agent entrance's settings repeat the shared service's common
  members and the broker form's (`COMMON_MEMBERS` and `BROKER_MEMBERS` in
  `crates/p-act/src/service/settings.rs`), not the local approver's
  (`LOCAL_MEMBERS`)
  ([`agent-entrance-only-from-stage-3`](adr/agent-entrance-only-from-stage-3.md)).

## 13. dcv-manager, feature by feature

| dcv-manager | In place | Where |
|---|---|---|
| OIDC login, session cookie, token refresh, logout | the auth proxy | outside |
| entitlement group checked at login and every request | `reserve_groups`, asserted per request | core |
| workstation list discovered from Prometheus `up` | the import | core |
| online / no DCV state | status source; `desktop` from the protocol's metrics | core, dcv |
| hardware from Prometheus (CPU, memory, GPU) | attributes from the import; `status.facts` where needed | core |
| live updates over WebSocket, 10 s heartbeat | SSE on every change | core |
| optimistic overlay (45 s) | not needed: the register is the truth for reservations; adapters show their own progress | - |
| reserve (claim helper at once) | reserve (core), then `start` (dcv) | core, dcv |
| desktop choice listed over SSH | `dcv.sessions` from the import | dcv |
| reserve as the shared account | `start` with `as` from `dcv.accounts` | dcv |
| connect (re-claim, connect URL) | `connect` | dcv |
| share by link | `connect`, copied | dcv |
| share with persons (`shared_with`) | sharees | core; passed on by dcv |
| release by the owner | release; seat released by the reconcile that follows | core, dcv |
| kick in debug mode, no server-side role | release of another's, administrators only, recorded | core |
| release of an unowned shared-account seat | drift: adopt or stop, administrators | dcv, core |
| per-host description, 200 chars | `note` | core |
| Grafana link from a build-time template | link templates per resource or per kind | core |
| `/api/version` | `GET /api/v1/version` | core |
| `descriptions.json`, `overlays.json` | SQLite | core |
| `trusted_networks` | `trusted_proxies` | core |
| in-process token store, `/auth/verify`, test token, log viewer | not ported (already unused or removed there) | - |

## 14. Tests

- Core: the operation table (3.3) as a matrix of person × groups ×
  resource state → done or the refusal code; capacity and "one place per
  person"; concurrent reserve from many tasks gives exactly `capacity`
  reservations; `until` releases with reason `ended`; adopt.
- Import: create, change, retire, un-retire; foreign id refused whole;
  unknown field, unknown capability and settings against the schema
  refused; `--check` writes nothing.
- Identity: headers from a trusted peer accepted, from another peer 400;
  no login 401; socket identity from a real `UnixStream` pair; tokens by
  scope, a host token refused for another resource and for any other
  route.
- Adapter contract, against the dummy adapter and fixture adapters written
  as shell scripts:
  each verb's input; a value outside the register's choices refused before
  `act`, and the dummy adapters taking what the core offers; exit codes 0,
  1, 2, other; time limit kills the
  process group; oversized and non-JSON output; a broken `describe`;
  `requires` and parameter schema enforced before `act`; a `secret-url`
  in no event, log line or MCP tool list; reconciling (a later state replaces an
  earlier one that has not gone through, a refused try whose target matches
  closes, a mismatch neither holds back nor is closed by hand, `applied`
  forgets nothing while a row is out of step, a new row starts with the
  register before its change, a retired resource that differs is listed); the UI
  panel and form rendered from a fixture `describe`.
- Link templates: a label with `&`, `#`, quotes stays inside its
  parameter; a non-http result dropped.
- Host: `notice`, `gate`, `busy` against fixture files (free, held,
  holder, sharee, shared login, exempt group, root, passed `until`,
  stale, missing, warn and enforce); `sync` against a test server (ETag,
  server down, recovery logged once); `claim` takes the user from
  `SUDO_UID` only and refuses when the server is unreachable.
- `dcv`: its tests are fundament's, where the adapter lives. Here the
  contract is tested, against the dummy adapter and the fixtures.
- MCP: tools generated from `describe`, secret actions absent; the rating
  rules of 6.1; release of another refused without the administrator
  group. The shared service side is p-act's to test.

## Rejected alternatives

- **Pushing the notice to hosts** over SSH with a forced command: it puts
  a server credential on every host and needs reconciliation for reboots
  and missed pushes; pull needs neither (8.1).
- **Adapters as in-process Rust traits**: every new adapter is a rebuild
  and a release of place, a crashing or hanging adapter takes the server
  with it, and adapters are bound to Rust and to place's internal API.
- **Adapters as MCP servers** (a long-running process, `tools/list` as
  `describe`): a later option for adapters that keep a connection open;
  not now, because it brings back a process to supervise and a protocol
  session for what one exec does.
- **Local claims on a host without the server**, reconciled later: two
  registers that disagree is the problem dcv-manager's overlay and drift
  already had; a local claim goes through the server or is refused (8.4).

## Phases

1. **Core, import, web UI, local command line.** Resources,
   reservations, events, the operation table, link templates, the import
   with `--check`, virtual resources, the proxy entrance and the Unix
   socket, the web UI with SSE, `--format json`, tokens, `place busy`.
   Usable by itself as a visible register: "who is on rt03".
2. **Hosts.** Host tokens; `place host sync`, `notice` (warn, then
   enforce), `busy`, `claim` / `unclaim`; status sources.
3. **The adapter contract and `dcv`.** `describe`, `status`, `act`,
   reconciling with the register, generic panels and forms, drift and adopt, a
   dummy adapter; the `dcv` adapter, in fundament; the dcv-manager table
   complete. Run beside dcv-manager on a few workstations, then replace it.
4. **Agents.** The MCP service with tools generated from `describe`, on
   p-act's broker form, once a site is at stage 3.

Later: person tokens for the command line elsewhere (needs the proxy rule
in 5.3); adapters as MCP servers; future bookings; telling logged-in users
when a reservation starts; asking the holder before an administrator's
release (approval system, section 9).

## Decided later (operator, 2026-11-19)

- **No future bookings for now.** No calendar in v1 or the phases above;
  `since` keeps room for a start in the future without a schema change.
- **The holder is not told when an exempt administrator logs in.** The
  exempt login is still warned at login like anyone else.

## Open questions

Found when the contract was built; none is decided. Each has proposed text.

- 10.2's action `adopt` has no way to ask the core to adopt. As built the
  core's own page offers on drift to record the person as holder, and an
  adapter declares no such action. Proposed, as 3.3 and 10.3 already have
  it: adopt is the core's operation, offered on drift from `foreign_holder`;
  the row `adopt` of the table in 10.2 goes, and the dcv adapter declares
  three actions. The contract does not change.
