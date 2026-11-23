# p-lace: report on S1 (core), S2 (import), S3 (config, identity, tokens), S6a (pure host side), the SQLite store, link templates, the command line, the HTTP API, the web UI and the host side

## What is built

The core of SPEC section 3, as a library (`p_lace`), and nothing else: no binary, no server, no database, no
surface (HTTP, CLI, socket, MCP, hosts, adapters).

- `model`: Resource/ResourceDef (3.1), Reservation (3.2), Person (5.4), Event (3.3), `Actor` (who is calling, with
  surface, call identifier, root flag, and a host token's `only_resource`).
- `store`: trait `Tx` (what one transaction reads and writes) and `Store::transaction`. `MemStore` runs a transaction
  on a copy under a mutex and keeps it only if the closure returns `Ok`. Its `put_reservation` refuses a second open
  reservation of one (resource, holder): the stand-in for the partial unique index.
- `ops`: `Core<S: Store>` with one function per operation, each one transaction, written once against `Tx`: `reserve`,
  `extend`, `share`, `unshare`, `hand_over`, `release` (holder and administrator), `adopt`, `edit_note`,
  `create_resource` / `edit_resource` / `set_retired` (source `ui`), `expire`, `see` (person cache), reads. The clock
  is a parameter (`now`).
- `validate`: strings from outside are checked where they enter with `p_ermit::text::check` (control characters and
  bidirectional marks refused; errors name the member, never the value: `Refusal` holds only fixed text), lengths in
  characters, id/kind charset, login/group charset (proposal), limits, nesting depth of JSON values.
- `error`: `Refusal` with `Code` (the SPEC list plus `unknown-reservation`, `unknown-person`), `Error::Storage`.

## S2: the import (SPEC 4)

`import.rs`: `parse(bytes)` (size, strict JSON through `p_ermit::json` so a repeated key is refused at every depth
including `attributes` and capability settings, `deny_unknown_fields` on the file, resources and links, schema
version 1, source a word and not `ui`, count) and `Core::import(actor, file, check_only, now) -> Plan`: everything is
validated first (each resource as `create_resource` does, duplicate ids), then one transaction reads, plans and applies.
The plan lists created, changed (with the member names), un-retired, retired and the count unchanged. `check_only`
returns the same plan and writes nothing. An id that belongs to another source (another import or `ui`) refuses the
whole import. The error names the place as `resources[N] id=<escaped, cut at 64>` and the member, never a value.
`Error::RefusedAt` carries the place.

**Stated gaps (not stubs):** (link templates were a gap here; see the last section.) Capability settings are checked
to be an object of clean strings, not against an adapter's JSON Schema (phase 3). There is no `PUT` route or
`place import` command (no surface yet).

## The SQLite store and link templates

**Dependencies** (fetched by the owner; `cargo build -p p-lace --offline` works): `rusqlite` 0.37 (`bundled`,
`libsqlite3-sys` 0.35), `minijinja` 2.24 (feature `fuel`, no new crate), `askama` 0.14 and `rust-embed` 8.14 (in the
manifest, **not used yet**). Declared `rust-version`s from `cargo metadata`: askama 1.83, minijinja 1.70,
rust-embed 1.80; `rusqlite` and `libsqlite3-sys` declare none. **MSRV 1.91 was not checked by compiling:** this machine
has rustc 1.97 only.

**`sqlite.rs`, the second `Tx`:** one transaction per operation as `BEGIN IMMEDIATE` (so two writers never interleave
their check and write); a partial unique index on (`resource`, `holder`) for open reservations (closed reservations are
kept with `closed`, `Tx::remove_reservation` became `close_reservation(id, at)`), its violation is the refusal `held`;
a foreign key from reservations to resources; events append-only by triggers; hand-written migration 1 recorded in
`PRAGMA user_version`, plus `application_id`, a newer or foreign database refused; WAL mode, `synchronous=FULL`, a busy
timeout (default 5 s, `open_with` for another). **Where it lives and who may read it:** the file named by
`server.database` (default `/var/lib/p-lace/place.db`). `SqliteStore::open` creates the file with mode 0600 and its
directory (one level only) with 0700; an existing file must be a regular file owned by the running user with no group or
other bit, an existing directory must be a real directory (not a link) owned by the running user or root that group
and others cannot write; otherwise it is refused naming the path. WAL's `-wal` and `-shm` files take the database file's
mode. Only the server's account and root can read the register. A busy database is `Error::Storage("the database is
busy")`, not a refusal, and nothing was written. Stored text is not validated again on reading (the file is the
server's own); a resource definition is read back through `p_ermit::json` and a damaged row is an error that names no
value.

**The same suites against both stores:** `tests/suites/{core,import,host}.rs` are included by `tests/store_mem.rs` and
`tests/store_sqlite.rs` (a new temporary directory, with a database of its own, per test, removed afterwards): 76 tests
each, plus 14 that are SQLite's own (modes of file, directory and WAL files under every umask; refusals of a file or
directory others can reach, a link, a directory in place of the file; reopening; every field round trip; migrations,
newer and foreign databases; events cannot be changed even by someone with the file; the unique index and the foreign
key without the checks; **two reserves at once on separate connections of one file** (16 threads for capacity 1 and 3,
and 12 presses by one person: exactly `capacity`, one event each); a reserve racing a release; **`SQLITE_BUSY`:** a
connection holding the write lock makes a reserve fail with "busy" after the timeout with nothing written, and the same
reserve works once the lock is gone, and a writer that arrives while a lock is held waits and succeeds; a time the
database cannot hold; damaged rows). Two *processes* were not used: threads with a connection each take the same file
locks, and a child process needs a helper binary; not done.

**Reads take the write lock too** (`Store` has only `transaction`): a read waits for a write. Fine at this scale; not
a decision anyone made.

**`links.rs`, link templates (SPEC 3.4):** `minijinja` with strict undefined, a custom auto-escape whose formatter
percent-encodes **every** inserted value (only `A-Za-z0-9-._~` kept) whatever the filter: `|safe` and `|e` do not lift
it; a work limit (`fuel`, 5000) stops a template that loops. A template that does not **parse** is refused when the
resource is defined (create, edit, import; naming `resources[N]`, never the template) and when the configuration is
read (`links.<kind>.<title>`); one that parses but does not render, or gives something that is not an `http(s)` URL
with a host (no control or bidirectional character, no white space, at most 2000 bytes) is **dropped**: not shown,
listed by `Core::links` and in `Plan::dropped_links` (also with `--check`, and again on every import until it is
fixed). The stored definition keeps every link as given, so importing the same file twice is no change. Server-wide
`[links.<kind>]` templates are rendered for every resource of the kind, after the resource's own. `status.query` and
`status.facts` are only syntax-checked as templates; they are **not** rendered yet (status sources are not built), and
what escaping they need is unsettled (`spec-changes.md` B8).

## The command line

`place` (`src/bin/place.rs`, `src/cli.rs`) with `clap` derive; every command builds one `api::Request` and runs
`api::execute`, which is the one place that turns a request into core operations and records (`schema_version` in every
JSON body, one `type` per record). The HTTP API and the socket will parse into the same `Request`s. Commands: `list`,
`show`, `who`, `reserve`, `extend`, `release`, `share`, `unshare`, `hand-over`, `adopt`, `note`, `busy`, `import
[--check]`, `resource add|edit|retire`, `me`; `--format json`, `--config`, `--database`. Exit codes 0, 1 (refused or failed),
2 (usage), 3 (`busy` found it reserved). Text from the register is escaped when printed. **Direct mode:** until the API
exists the command line opens the database itself as the running account (see `spec-changes.md` B11). Not built:
`host`, `adapter`, `act`, and `--server` (HTTP to another machine with a person token).

`Core::overview`, `view` and `open_reservation` (`views.rs`) are the reads the command line needed.

Found by the tests: `jiff::civil::Date::at` panics on `25:00`; the time parser validates through `Time::new` first. The
civil parser also drops an offset (`+05:00`), so an RFC 3339 time is read as such first.

Run: `cargo test -p p-lace --offline` (17 tests in `tests/cli.rs`: every command as different people against a real
SQLite database in a new directory with a fixed clock; usage and exit codes; JSON records; times and durations;
text from the database escaped; a database or settings file others can reach refused; and the real binary as the
running account: `me`, `resource add`, `reserve`, `busy` exit 3, refusal exit 1, usage exit 2, `--help`, the database
mode) and the rest of the crate, under umask 022, 002 and 077; `cargo clippy -p p-lace --offline --all-targets --
-D warnings` clean. Not verified: the binary as another user or as root; direct mode on a database written by a running
server (concurrent use works by SQLite's locks, but no server exists to test with); the system time zone (tests use UTC
and a fixed offset).

## The HTTP API, the local socket and tokens

**Built** (`server.rs`, `client.rs`, `tokenops.rs`, `api.rs`): one axum router that parses a request into an
`api::Request`, learns who is calling in the one way its entrance allows, checks the credential's scope
(`Scope::permits`) and runs `api::execute`; the routes of SPEC 11.1 plus the additions of `spec-changes.md` B13; Server-Sent
Events from the event table; entrances `Tcp(peer)` and `Unix{uid, gid}` attached by the accept loops (identity headers only
from a trusted peer by the TCP peer address, `X-Forwarded-For` never read; on the socket only the kernel's identity;
bearer tokens only on TCP; a bearer token together with identity headers refused); `Content-Type: application/json`
required on every request that changes anything (B12, cross-site requests); bodies read through `p_ermit::json`
into typed structs that refuse unknown members; token create/list/revoke/authenticate over both stores (migration 2),
`person` token groups with the age bound, host tokens naming login and groups, never an administrator; a `header_read_timeout` of 10 s (no other
timeouts), at most 256 connections per listener; `bind_unix` (directory
0755, socket 0666 set explicitly, a stale socket replaced, anything else at the path refused); the 30-second sweep;
`place serve` (SIGTERM stops it and removes the socket). The command line now goes through the socket by default
(`client.rs`: one request becomes one or more API calls, the answer is read back into the same records); `--direct` is the
explicit fallback for the server's account and root. `place token create|list|revoke` and `place serve` exist.

**Run:** `cargo test -p p-lace --offline`, all three umasks: `tests/api.rs` (18: every route, statuses and codes, strict
bodies and queries, the content-type rule, identity from the proxy, the peer rule, malformed headers, per-request groups,
the socket entrance in process, token scopes for read, host and person tokens, ETag/304, the event stream with backlog
and a later change), `tests/socket.rs` (7: the command line through a **real Unix socket** under /tmp/claude as
different people, the same answers as `--direct`, a failing group lookup is "unavailable", one person pressing
`reserve` on ten connections at once gets one, the socket's mode and directory and a stale socket, an unreachable server,
`place serve` as a **process** with the kernel's real credentials over the socket and a clean SIGTERM), `tests/suites/tokens.rs`
(5 per store) and the rest. `cargo clippy -p p-lace --offline --all-targets -- -D warnings` is clean.

**Not verified, and what a real listener still needs:**
- **TCP was never bound** (blocked here). The router is called in process with the entrance attached; the same router
  serves the socket for real. A real TCP listener has not seen a real proxy, a real `Remote-User`, HTTP/1.1 keep-alive
  across requests, chunked or slow bodies, or the 10-second header timeout. To try it: set `server.listen`, run `place
  serve`, `curl -H 'Remote-User: x' -H 'Remote-Groups: g' http://127.0.0.1:8470/api/v1/me`; put the real proxy in front
  (it must remove these headers from the client's request, SPEC 5.1).
- Body limits are tested with whole bodies; a streamed body that is larger than `MAX_BODY_BYTES` on a real connection is
  limited by axum's `DefaultBodyLimit` (set to the import limit) and by the route check, not tested over a connection.
- The event stream is tested in process; slow or many listeners (a `broadcast` channel of 64 lags a slow one: it then
  catches up by reading the events table) are not load-tested.
- No TLS (the proxy ends it), no systemd unit (`contrib/` does not exist yet), no rate limiting, the `tracing`
  subscriber writes to stderr only.
- Direct mode and a running server on one database work by SQLite's locks; not tested under load.

## The web UI (first version, without htmx)

`ui.rs`, `templates/*.html` (askama), `assets/` (rust-embed with `debug-embed`: the bytes are in the binary in every build).
Pages: list with filters and "mine" first, resource page (reserve, extend, share, hand over, release, note, history,
retire), administration (tokens, new virtual resource), the page for "the proxy sent no identity". Everything shown is read
through `api::execute` as the person who looks; every string from outside goes through `p_ermit::text` and then askama's
HTML escaping. Changes are API calls sent by our own `assets/app.js` as JSON (B12); the page works without htmx. Strict
Content-Security-Policy, no inline script or style (tested on every page), cache headers and ETags for assets, an asset
URL carries the file's hash. The vendored htmx and `sse.js` are expected in `assets/vendor/` with `MANIFEST` lines
(`file version sha256`); a test compares the embedded bytes with them and says SKIPPED while there are no files.

**Run:** `tests/ui.rs` (15): policy headers; no inline script/style/handler/external origin on any page; assets (types,
hash in the URL, immutable cache, 304, path traversal); `app.js` passes `node --check`; the vendored-hash test
(SKIPPED: no files yet); the list (holders, links, mine first, filters); the resource page for a holder, a sharee, another
person, a person who may not reserve, an administrator, a resource administrator, a retired resource; the admin page;
no identity, a token, another peer, the local socket; only GET reaches pages; `<script>`, attribute break-outs and a hostile
display name escaped; control and bidirectional characters in the register made visible; a 100 000-character text cut; and that
**every form and button of the pages names an existing route and members the API accepts** (a stand-in for the browser
that builds the body the way `app.js` does). All crate tests under umask 022, 002 and 077; clippy clean.

**Not verified:** **no browser was used**, so `app.js` has never run (only syntax-checked with `node --check`): the
form-to-JSON conversion, `datetime-local` handling, the confirm dialogs, the secret display, the reload on events and the
rendering and layout are untested. The pages were never seen by a person. htmx and its SSE extension are not there.
Accessibility, small screens (the CSS is responsive by construction, not by look) and dark mode were not looked at.

## The host side (SPEC 8, phase 2)

`hostcmd.rs`, `host.rs` (decisions), `contrib/` (the host and server units, a sudoers example). `place host sync|claim|unclaim|
notice|gate|busy|install|uninstall`, and `place reserve`/`release` on a host through `sudo -n ... host claim|unclaim`. The
network sits behind `HostApi`; the real implementation is `ureq` with rustls, https only (or loopback http), the token from a
0600 file. Details and the decisions I had to take: `spec-changes.md` B18.

**Run:** `tests/host_cmd.rs` (20): `sync` against the **real router** in process (first write, 304 renews `fetched_at`, a change,
a wiped copy, a damaged copy, the server down leaves the copy as it was, revoked and wrong-resource tokens, a 5xx, answers that are
another resource's, not a notice, with a repeated key, with an unknown member, with hostile text: none is written), the loop's two
log lines with the poll interval passed and no real waiting, `caller_from_sudo` (every way `SUDO_UID`/`SUDO_USER` can be wrong; a
failing group lookup refuses), `claim`/`unclaim` through the server by the register's rules and recorded with surface `host`
(`not-allowed`, `held`, a host naming `site-admins` cannot release another's place, another resource), the server down refuses and
names it, the commands through `run()` (claim then a refreshed copy, refusals, `notice`/`gate`/`busy` matrix over fixture copies
including stale, unreadable, groups that cannot be read, `PAM_TYPE`), `install`/`uninstall` against fixture PAM files
(order, marks, idempotent, byte-for-byte restore, modes, a missing service skipped, other services untouched), the token file's
modes and that no token is in an error, https/loopback only, the host's resource name, and `place reserve`/`release` through a
fake `sudo` that records its arguments (argv names no user) into the real binary, which refuses because nothing listens.
All crate tests under umask 022, 002 and 077; clippy clean.

**Not verified:** the real TCP and TLS connection (`UreqApi`: certificate validation, redirects, timeouts, proxies) was never made:
blocked here, so `sync` and `claim` have not talked to a real server over the network. Not run: PAM (`pam_exec` with `sshd`/`gdm`),
`sudo` itself and a sudoers rule, systemd units (`systemd-analyze verify` was not run), `systemd-tmpfiles`, a desktop notification,
`gate` as root on a real login, `install` on a real `/etc`. The sync loop's real sleep. `notify-rust` is not used.
`sync_once`'s write-failure test is skipped when run by an account a read-only directory does not stop (root).

**The vendored htmx files arrived** (`assets/vendor/htmx.min.js`, `sse.js`; I recorded their SHA-256 in `MANIFEST` and the
embedded-bytes test now really runs). htmx reports version 2.0.4; `sse.js` carries no version, recorded as `unversioned` (to
ask the owner). (Superseded: see the next section.) A `build.rs` now makes cargo rebuild when `assets/`
changes (rust-embed bakes the folder in and cargo did not notice a new file).

## The pages on htmx (the owner's answer to B17)

htmx 2.0.4 and htmx-ext-sse 2.2.2 (versions and SHA-256 checked against what the owner reported and recorded in `assets/vendor/
MANIFEST`; the embedded-bytes test runs). Every request of a page is now htmx (`hx-post|put|patch|delete`, `hx-confirm`,
`hx-swap="none"`), and the page refreshes `#content` on the server's events and after its own changes. `assets/app.js` shrank to
what htmx cannot do: the extension `place-json` (JSON body, typed members, the `Content-Type` header of B12), showing a refusal
or a token's secret, localising times, and holding a refresh back while someone types. No third vendored file (json-enc could not
convert types). htmx is configured without eval, inline styles and history, same-origin only; the CSP is unchanged.

**Run:** `tests/ui.rs` (16) now also checks the wiring on every page (script order, `hx-ext` on the body, the SSE connection, the
content refresh address, the htmx settings, none of the htmx features that need eval, every request `hx-swap="none"` and only to
the API) and that every form and **button** names an existing route with members the API takes. New `tests/app_js.rs` runs
`tests/app_js_test.js` under **node** against stand-ins for the browser: typed members (time to ISO, list, int, bool, json, prefix,
null-empty), what a form or button stands for, the extension (JSON and header except for GET), what happens with an answer
(success refreshes, a refusal is shown as text, a secret is shown once, goto, ignoring elements that are not ours), the typing
guard, the dirty mark. All crate tests under umask 022, 002 and 077; clippy clean.

**Not verified:** still no browser. Real htmx has not processed these pages (attribute inheritance of `hx-ext` from `<body>`
merged with `hx-ext="sse"` on `<main>`, the SSE extension reconnecting, `hx-select`/`outerHTML` swaps of `#content`, the
`DELETE` with a JSON body, `htmx:afterRequest`'s `detail.successful`), nor have layout, dark mode or small screens been seen.
The node test stands in for the DOM and for htmx's event objects as I read the 2.0.4 source and docs, not as I watched them run.

## Outgoing URLs and TLS (the host side's `UreqApi` and the workspace's rule)

Closed: `UreqApi` now uses the workspace's two shared pieces from p-act, depending on `p-act` with **only** `https-client` (`default-features =
false`): `p_act::url_rule::check_url` (https with a DNS name, or plain http only to a strict loopback literal; never `localhost`, never an IP
literal off loopback; no credentials, fragment, control or non-ASCII character, 2048 bytes at most) and `p_act::https::agent` (TLS 1.3 only, `ring`,
exactly one root from a PEM, https only, no redirect, no proxy from the environment). `ureq` is `=3.5.2` like p-act's.

- **Nothing of `formats` comes along:** `cargo tree -p p-lace -e normal` shows p-act with feature `https-client` only and under it `libc`, `p-ermit`, `rustls`,
  `ureq`; no `tempfile`, `thiserror`; `base64` is in the tree only through `ureq` itself.
- **`[host] tls_root`:** a PEM file (a settings file's rules: regular, owned by root or the running user, no group or other write bit; a certificate is not secret),
  the site's one root, **required when `host.server` is https; there are no public roots.** `Config::check` refuses a `host.server` that fails `check_url` and an
  https server without `tls_root` (naming the member, never the value); `HostEnv::api` reads the file and builds the agent.
- **Plain http (loopback literal):** the shared `agent` is https only, so for `http://127.0.0.1` p-lace builds a plain `ureq` agent itself, with the same
  hygiene: no redirect, no proxy from the environment, timeouts.
- **The stopgap is removed.** What it covered beyond the rule: nothing that matters. It refused a space, control or non-ASCII character, `@` and `#` anywhere in the
  string; `check_url` refuses those in the host part (credentials, fragment) and anywhere for space, control and non-ASCII; the one difference is an `@` in a path or
  query, which `check_url` allows and which is harmless.
- **Tested:** `host_cmd.rs` (22): every way a URL can be off the rule (a name over http, an IP literal over https, credentials, fragment, space, non-ASCII, a
  strict-literal check `0x7f.1`), https without a root, a root that is not one certificate (not echoed), the root file's modes, the commands refusing an https server
  without a root and a server off the rule, and a good root and token reaching the network and failing with "cannot reach the server". `config.rs`: `host.server` and
  `host.tls_root`. **Not tested here:** a real TLS handshake (TCP is blocked): that the server's certificate must chain to the root, that TLS 1.2 is refused and that a
  redirect is not followed are p-act's tests of `p_act::https`, not re-run here.

## What the tests need from the machine

`node` (two tests: `tests/app_js.rs` and the syntax check in `tests/ui.rs`; skipped without it, a failure under `PLACE_TESTS_STRICT`); a
directory in which a Unix socket can be bound (`tests/socket.rs` tries `/tmp/claude`, then `/tmp`, then the system's temporary directory,
whichever exists and is writable and gives a path of at most 100 bytes); a POSIX `sh` (the fake `sudo` script of `tests/host_cmd.rs` uses
only `printf`, `shift` and `exec`: an earlier `echo "$@"` broke under dash, where `echo -n ...` takes `-n` as its option). No test needs
TCP, a particular account name, or a particular checkout path.

## Assumed, for the owner to confirm

Built on defaults where the SPEC is silent or contradicts itself. Each rule sits in one place; "if otherwise" says what
changes. Questions are numbered as in the first report to the team-lead.

| Q | Default built | Where in code | If the owner says otherwise |
|---|---|---|---|
| 1 | An administrator (resource's, server's, root) may reserve without being in `reserve_groups`; capacity and `max_until` apply to them | `Core::may_reserve` (ops.rs) | drop `|| self.is_admin(..)` |
| 2 | `held` = exclusive resource taken, or the person already holds one; `full` = capacity above 1 and no place; added codes `unknown-reservation`, `unknown-person` | `Core::place`, `error::Code` | change the code chosen in `place`; the closed list is the `Code` enum |
| 3 | **Decided (age bound added):** hand-over target: seen, groups asserted through the proxy/socket at most `token_groups_max_age` ago, in `reserve_groups`, holds none; the old holder holds nothing; the new holder leaves the sharees | `Core::hand_over`, `Person::fresh_groups` | the group check is decided; keeping the old holder as sharee is still an assumption |
| 4 | Adopt creates a person row for the vouched login | `Core::adopt` | require `tx.person(holder)` to exist |
| 5 | Retire keeps open reservations; reason `retired` unused; `ui` resources can be un-retired | `Core::set_retired`, `ReleaseReason::Retired` | release in `set_retired`; refuse `retire == false` |
| 6 | Every operation first runs `expire(now)` in its own transaction; `until == now` is over | `Core::expire` and the first line of each operation | call it only from the sweep (then a held-but-over reservation blocks until the sweep) |
| 7 | `until` after now and at most `max_until` ahead, for everyone and for extend; `None` always allowed | `Core::check_until` | skip for administrators; forbid `None` |
| 8 | **Decided:** a host actor (`Credential::Host`) reserves/releases its resource only and is never an administrator; a person token never satisfies admin_groups | `Core::scope`, `Actor::can_administer` | n/a |
| 9 | Share/unshare idempotent, no event if nothing changed; share all-or-nothing | `Core::share`, `unshare` | n/a (behaviour, not a SPEC rule) |
| 11 | Bounds (labels 32, key 63, value 200, links 32, capacity 1..=1000, JSON depth 8, sharees 32, purpose/note 200 as SPEC) and the login/group charset: 1-64 chars, no control/bidi, no whitespace, none of `, : /`. No guess at real logins: strictest | constants and `account` in `validate.rs` | change the constants / `account` |
| 12 | Strings validated at entry with `p_ermit::text::check` | `validate::plain` | (confirmed by team-lead as README's rule) |
| 20 | A note edit and every resource change append an event; `see` writes none | `Core::edit_note` etc. | remove the `log` call |
| 15 | `notice` settings are only checked to be an object with clean strings; no schema | `validate::resource_def` | add the schema when specified |
| 21 | Only the proxy (`Web`) and the local socket (`Cli`) assert groups into the cache | `Core::see` | add surfaces (e.g. `Api`) or drop `Cli` |
| 22 | Exit-code table, notice settings schema, stale-copy wording, config keys, repeated-header handling: see `spec-changes.md` B1-B6 | `host.rs`, `validate::notice_settings`, `config.rs`, `identity.rs` | change the constants / functions named there |
| 16 | Only a server administrator (root, or a person in the server's `admin_groups`) imports; a host token never | `Core::import` -> `require_server_admin` | name another who (the SPEC says "provisioning runs `place import`" without saying as whom: a token scope?) |
| 17 | Import limits: 4 MiB, 10 000 resources | `import::MAX_IMPORT_BYTES`, `MAX_IMPORT_RESOURCES` | change the constants |
| 18 | `note` is never touched by an import (kept on update, empty on create); an import of an already retired-and-still-absent resource does not move its retirement time; un-retire keeps the reservations | `import::apply`, `plan_steps` | n/a |
| 19 | One event per created/changed/retired/un-retired resource, by the importing actor; unchanged resources write none | `import::apply` | n/a |
| 14 | No outbox; adapter events not in S1 | (absent) | phase 3 |

## S3 and S6a (owner decisions 1-3 built; MCP not)

- Core: `Actor.credential` (`Full`, `Host{resource}`, `PersonToken`; the last two never administrators);
  `Person.groups_at` and `Person::fresh_groups`; `Core::see` takes the surface, and only `Web` and `Cli` assert groups
  into the cache; `Policy.groups_max_age` (default 7 days); hand-over refuses a target whose groups are older or never
  asserted, with "the person must visit once".
- `config.rs`: `/etc/p-lace.toml` through `p_ermit::settings` (file checks, unknown/repeated key refused), then every
  member checked, errors name file and member and never the value; durations `<digits>s|m|h|d`; `Config::policy()`.
- `identity.rs`: `ProxyTrust::identify(peer, headers)` (the TCP peer decides, never `X-Forwarded-For`; identity header
  from another peer is `UntrustedPeer`, not anonymous; repeated or malformed headers refused; whole values are
  checked before trimming, because `trim` would swallow U+0085); `socket_identity` / `socket_actor` over a
  `LocalAccounts` trait with `SystemAccounts` (`p_ermit::peer::account_of`, `getgrouplist`).
- `token.rs`: `generate` (32 random bytes, `place_` + hex, SHA-256 stored), `verify` (every record compared in
  constant time, expiry), `Scope::permits(Need)` (the table of 5.3), `host_actor`, `person_actor`, `view` ("groups as
  of").
- `host.rs`: the server read model (`Core::notice`, `holders`, `NoticeBody::etag`), `NoticeFile` read (owner and mode
  checked, strict JSON, validated, refused whole) and written atomically (0644 explicit), and the host's pure
  decisions `state`, `notice_text`, `gate`, `busy`, `busy_from_holders` with the exit codes as constants. All text
  from the file is escaped when printed. The clock is a parameter.
- `proposals/spec-changes.md`: decided changes (A1-A5) and undecided ones (B1-B6) as old/new sentences.

Run: `cargo test -p p-lace --offline`: 97 tests (core 42, import 14, config 6, identity 10, tokens 7, host 18) pass
under umask 022, 002 and 077; `cargo clippy -p p-lace --offline --all-targets -- -D warnings` clean.

Not verified in S3/S6a: no listener of any kind (the header decision is tested on `IpAddr` values and header lists,
not on a connection; TCP is blocked here); the real `SO_PEERCRED` test runs on a `UnixStream` pair and checks my own
uid, account and primary group only (other users and root cannot be tested here; on a system where peer credentials
are unsupported it says SKIPPED and fails under `PLACE_TESTS_STRICT`); `getgrouplist` through `libc` is exercised for
my own account only; `place host sync`, `claim`, `unclaim`, `install`, PAM (`pam_exec`), the desktop notification and
the systemd units do not exist; `gate` is a function, not yet a PAM program; `notice` and `gate` read the file with
the owner check of `p_ermit` (root or the running user), which I have not run as root. The token store (persistence of
`TokenRecord`) needs the database. `Core::notice` does not write: reservations that are over are left out of the
body, the sweep still has to run.

**Moved:** `identity::SystemAccounts` now uses `p_ermit::peer::account_of` and `account_groups`; `libc` and `nix` are
gone from the manifest and the crate has `#![forbid(unsafe_code)]`. `LocalAccounts::groups` returns a `Result`; an
`Err` makes `socket_identity` fail with `SocketError::GroupsUnavailable` (see `spec-changes.md` B7). `account_groups`
is tested here only through my own account (its Linux typing is uncompiled and unrun on this machine).

## What was run in S1 and S2, and passed

`cargo test -p p-lace --offline` (39 tests in `tests/core.rs`, 14 in `tests/import.rs`), under umask 022, 002 and 077; `cargo clippy --all-targets
-- -D warnings` clean. The tests cover: every row of the table in 3.3 (who may reserve: person in group, outside
group, resource administrator, server administrator, root; empty `reserve_groups`; extend, share/unshare, hand-over,
release by holder and by administrator and the event with who; adopt; note; create/edit/retire of `ui` resources,
imported ones refused); capacity (1, 3) and one place per person; retired; `until` boundaries (now, past, +90 days,
+90 days and one second); end time releases with reason `ended` by `server` at the moment itself, and an operation
never sees an over reservation; host token scope; a refused operation leaves nothing behind; the store's rollback;
the unique second line; a C1 control character, a bell, a newline and a bidirectional mark through every input and
that errors do not echo the value; sequence numbers; two many-thread tests: 24 threads reserving a resource of
capacity 1 and of 3 get exactly 1 and 3 reservations and one event each, and one person pressing 16 times at once
gets one.

S2 tests (`tests/import.rs`): the SPEC's example file imports; unknown field (top level, resource, link) and a typo
in `reserve_groups` refused; repeated key at the top, in a resource, in `attributes`, in capability settings, in
`labels` (error says where, not what); wrong version, bad or `ui` source, trailing text, non-UTF-8, oversize; same file
twice changes nothing and writes no event; changed fields named, note and reservations kept; retire, open reservation
kept, un-retire (with the event sequence); other sources and `ui` untouched; foreign id (another source and `ui`)
refuses the whole import with nothing applied, naming `resources[1]` and the id; eight kinds of invalid resource each
refuse everything and name `resources[2]`, a C1/bidi/bell character in a label, an attribute or a link title is
refused and not echoed; `dcv` accepted as a configured adapter, an unknown capability refused; non-administrators and a
host token refused; `--check` returns exactly the plan of the real run and changes neither resources nor history, and
also reports refusals; a hostile or 5000-character id appears escaped and cut.

## What was not verified

- **Real concurrency across processes.** "Two at once" is tested on the in-memory store and on SQLite with a connection
  per thread; not with separate processes.
- No time passes in any test (time is a parameter); the 30-second sweep task does not exist yet.
- Capability settings are only checked to be objects with clean strings (adapters: no `jsonschema` yet).
- The outbox (adapter events in the same transaction) is not built: it needs `describe` (phase 3).
- Surfaces, identity (proxy headers, socket, tokens), the `place import` command and `PUT import/<source>`, CLI, hosts, adapters, MCP: not started.
- The crate is not a workspace member in the commits of this branch (the team-lead adds the member line in the merge); I build with that one line as an uncommitted change to the root `Cargo.toml` and do not commit it or `Cargo.lock`.
- Not run: workspace-wide tests, `cargo fmt` (not asked, not run).

## The second implementation compared (the WIP of 2026-11-19, commit 0109109)

Another agent wrote phase 1 against the same SPEC on 2026-11-19 (branch `wip/p-lace-main-checkout`, about 5,200 lines, axum,
askama and rusqlite used directly, never known to build). It was read, not built (axum and hyper are not in the offline
registry). Each difference was decided as taken into this design or not. Outside `crates/p-lace` the WIP changed only the
root `Cargo.toml` (the member line, which is in place here) and `README.md`.

**Taken (5):**

- **An administrator's release is shown to the holder** (SPEC 3.3: "the holder sees it on their next visit"; the confirmation
  of the release already promised "They will see that it was ended."). A `Released` event now names the holder in `detail` (every
  reason); `Tx::admin_releases_of` (both stores; SQLite migration 3, a partial index); `Core::released_by_admin`;
  `GET me` carries `released_by_admin` (the last `views::RELEASE_NOTICE_DAYS` = 7 days); the list page shows each as a notice
  and `place me` prints a line. Test: `a_holder_is_shown_an_administrators_release_on_the_next_visit` (tests/ui.rs), and
  the socket test's `me` line.
- **A retired resource stays in view of whoever still holds it** (SPEC 4: "the holder is shown that it is retired"). Before,
  the default list and even `state=mine` hid it from its holder. Test: `a_holder_still_finds_a_retired_resource_they_hold`.
- **`place busy` with the server unreachable exits 4 (unknown)**, not 1 (SPEC 8.3: "the same answers" as `place host busy`;
  a lifecycle play that tells 4 from 3 and 0 must not read a dead server as a refusal). `spec-changes.md` B1 updated. Test:
  `place_busy_is_unknown_when_the_server_cannot_be_reached` (tests/socket.rs).
- **The resource page of a resource with `notice` says that hosts learn of a change at their next poll** (SPEC 8.1: "the web
  UI says so on a resource with `notice`"). No test (a sentence on a page).
- **Retiring a retired `ui` resource, or bringing back one that is not retired, changes nothing** (no new time, no event), as
  the import already does for an absent resource. No test.

| Area | Difference (WIP against this crate) | Taken | Reason |
|---|---|---|---|
| model, validation | Login charset `[A-Za-z0-9._@-]`, 1-64, no leading `-`; here any text without whitespace, `, : /`, control or bidi | no | Q11 is the owner's; question 1 |
| model, validation | Group names may hold spaces, `/` and `:` (only a comma and edge spaces refused); here whitespace, `, : /` refused | no | Q11; question 2 |
| model, validation | No upper bound on `capacity`, list sizes or JSON depth | no | this crate bounds them (Q11) |
| model, validation | `name` stored as the id when empty | no | equal: `display_name()` here |
| core | Hand-over target may be an administrator of the resource, by cached groups without an age bound | no | SPEC 3.3 says `reserve_groups`; the age bound is decided (A3) |
| core | Hand-over refused on a retired resource | no | not in the SPEC; question 3 |
| core | Retire and un-retire idempotent | **yes** | see above |
| core | `edit_resource` writes no event when nothing changed and names the changed fields | no | equal worth; the import here names fields, a `ui` edit names none |
| core | The note's text in the event | no | the history here names logins only; the note is on the page |
| core | Release events carry the holder | **yes** | needed for SPEC 3.3; see above |
| core | A person row is written only when something changed or a minute passed | no | an optimisation nobody asked for; reads take the write lock anyway (B10) |
| SQL schema | One column per field; seconds; end reason and who on the reservation row | no | equal: the definition as JSON, nanoseconds, the reason in the event |
| SQL schema | `rusqlite_migration` | no | a dependency; migrations here are by hand with `user_version` and `application_id` |
| SQL schema | No check of the database file's or directory's mode | no | the 0600/0700 rules here are stricter |
| SQL schema | Tokens keep a `label` and are kept when revoked | no | SPEC 5.3 asks for neither; revoke deletes here |
| SQL schema | Token creation and revocation as events (with no resource) | no | events here are a resource's history (`resource NOT NULL`); question 4 |
| import | The stored definition drops links that render to nothing | no | B9: kept as given, reported on every import |
| import | A summary event `imported` with counts | no | goes with the imports view (question 5) |
| import, links | `\|safe` in a link template lifts the percent-encoding | no | every value is encoded here whatever the filter (stricter) |
| import, links | URL checked by `http::Uri` | no | the check here is stricter (no white space, control, bidi; 2000 bytes) |
| tokens | `place_<id>_<secret>`, looked up by id, one constant-time compare | no | equal: every record compared here |
| tokens | A person token acts with the cached groups, no age bound | no | decided (A2) |
| tokens | A person token only through the proxy; a read token refused for non-GET by method | no | B14 (the socket too); the scope table decides here |
| identity | Header values trimmed before checking | no | whole values are checked first here (the U+0085 trap) |
| identity | Repeated identity headers not refused | no | refused here (B6) |
| identity | Root on the socket an administrator; peer credentials through axum's connect info | no | same here (`p_ermit::peer`) |
| HTTP API | `schema_version` accepted (optional, must be 1) in request bodies; here an unknown member (400) | no | whether SPEC 11.1's "in every body" covers requests is open; question 6 |
| HTTP API | SSE from a broadcast channel with a `resync` event on lag | no | a lagging listener catches up from the events table here |
| HTTP API | The import's path source must equal the file's | no | same here |
| HTTP API | History newest first with `before`; error code `internal` (500) | no | equal: oldest first with `next_before`; `unavailable` (503) |
| HTTP API | `busy` lists the holders | no | equal: a `busy` record with the printed line here |
| web UI | Notice of an administrator's release on the list page | **yes** | SPEC 3.3; see above |
| web UI | Retired resources the viewer holds in the default list and in "mine" | **yes** | SPEC 4; see above |
| web UI | Hint about the hosts' poll on a resource with `notice` | **yes** | SPEC 8.1; see above |
| web UI | A `datalist` of every person seen for share and hand-over | no | it shows every login to everyone who manages a reservation; question 7 |
| web UI | Administration: sources with counts of active and retired resources, the last 20 imports | no | B17 left it out; what SPEC 11.2 "imports" should show is open; question 5 |
| web UI | A page of its own for tokens, with labels | no | tokens are on the administration page here |
| web UI | Changes as form posts guarded by `HX-Request` | no | JSON with the content-type rule here (B12, B19): one rule for the API and the pages |
| web UI | State `partly-held` for capacity above 1; "mine" includes sharees | no | SPEC 11.1's state list; SPEC 2: a sharee holds nothing |
| web UI | Assets cached an hour without a hash in the URL; dark mode | no | hashed URLs, immutable, here; dark mode exists here |
| CLI | `place busy` with the server unreachable: exit 4 | **yes** | SPEC 8.3; see above |
| CLI | Times shown in the local zone | no | B11: UTC with `Z` on the command line |
| CLI | `resource restore`, `--attr`, `--link`; `token create --read --label` | no | equal: `retire --undo`, `--json` for a whole definition; `--host`, `--person` exist here |
| config | Durations through `jiff::Span` (`1h30m`) | no | B5: `<digits><unit>` only |
| config, contrib | `contrib/p-lace.toml` and a test that it parses | no | SPEC 12 holds the example and `TRYOUT.md` a working one; a third copy to keep in step |
| contrib | `p-lace.service` | no | the unit here is the same with more hardening; the host unit and the sudoers example exist only here |
| outside the crate | `README.md`: the p-lace row says "Phase 1 (...)" and the paragraph counts p-lace among the first versions | no | outside `crates/p-lace`; question 8 |
| time formatting | `18:00`, `2026-11-20T09:00`, RFC 3339, `3h`, `2d` | no | the same forms here (with the `25:00` panic guarded) |
| error texts | Messages name the id or login (`no resource ws01`) | no | a message here names the member, never a value |
| tests | Properties the WIP tests: the reserve matrix; capacity and one place per person; `until` bounds; holder and administrator operations; note; `ui` resources; release with reason `ended`; 16 threads on one file give exactly `capacity`; events append-only; identity headers only from a trusted peer (else 400); no identity 401; control and bidi characters refused and not echoed; a non-ASCII group and name accepted; tokens by scope; a revoked token refused; import over the API with `check` and with a path naming another source; the pages; the `HX-Request` guard; the socket identity and a socket end to end; link values staying in their parameter; non-http links dropped; per-kind links; the default and the shipped config valid; durations | no | each is covered here (`tests/suites/*`, `api.rs`, `ui.rs`, `socket.rs`, `links.rs`, `config.rs`) or belongs to a part not taken |

**Questions for the designer or the owner:**

1. **The login charset before phase 3.** A login here is any text without whitespace, `, : /`, control or bidi character, so
   `x;reboot`, `$(id)` or `-x` is a login. Through the proxy it comes from the identity provider, through `adopt` from an
   administrator, through a host token from the host's root. Phase 3 hands logins to `ssh <manager>@<host> sudo -n
   <claim_helper> --user <login>`, and ssh joins its arguments into one shell command line on the far host. The WIP used
   `[A-Za-z0-9._@-]`, not starting with `-`. Proposal: a POSIX-like login charset (Q11) before the `dcv` adapter is built.
2. **Group names from an identity provider.** A group with a space (`Domain Users`) or a full path (`/lab/ws-users`, a
   common default of group mappers) makes `identify` refuse the whole request with 400, so that person cannot use place at
   all. The socket leaves such a group out instead (B7). Either widen the group charset (the WIP allowed spaces and `/`) or
   leave such groups out on the proxy path too (no `reserve_groups` can name them). Not changed: it is Q11 and a decision
   about what a misconfiguration looks like.
3. Hand-over of a reservation of a retired resource: allowed here, refused by the WIP. The SPEC says a retired resource
   "takes no new reservation"; a hand-over makes a new holder, not a new reservation.
4. Token creation and revocation are in no history (only the `tracing` log). Should they be events (the table then needs
   events without a resource)?
5. What the administration page should show for "imports" (SPEC 11.2). The WIP showed sources with counts and the last 20
   imports (from a summary event). Nothing is built here beyond a pointer to `place import`.
6. Does SPEC 11.1's "`schema_version` in every body" include request bodies? Here a request body with it is refused (unknown
   member); the WIP accepted it when it was 1.
7. A list of the persons seen, to pick sharees and new holders (SPEC 5.4, "for picking sharees"): everyone who may manage a
   reservation would see every login the server has seen. Wanted, or only by typing?
8. The root `README.md` still says p-lace is "Spec only, no crate yet" (the WIP had updated it). For whoever lands.
9. `RELEASE_NOTICE_DAYS` (7): SPEC 3.3 says "on their next visit"; a visit is not recorded apart from the request that makes
   it, so the notice stands for 7 days. One constant in `views.rs`.

**Not verified:** no browser (the notice and the hint are tested as HTML only). Migration 3 ran on the tests' fresh databases
and on reopening them, not on a copy of a register written by the version before.
