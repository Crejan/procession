# p-lace: report on steps S1 (core), S2 (import), S3 (config, identity, tokens) and S6a (the pure host side)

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

**Stated gaps (not stubs):** link templates are not checked (needs `minijinja`): a link's `url` is only text-checked,
and the "must be http/https, else dropped and reported" rule of 3.4 is not implemented. Capability settings are checked
to be an object of clean strings, not against an adapter's JSON Schema (phase 3). There is no `PUT` route or
`place import` command (no surface yet).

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

- **Persistence and real concurrency.** The only store is in memory. "Two people at once" is proven for the rules and
  a mutex-serialised store, not for SQLite `BEGIN IMMEDIATE` or the partial unique index: that needs `rusqlite`,
  which is not in the local registry.
- No time passes in any test (time is a parameter); the 30-second sweep task does not exist yet.
- Link templates are not validated (needs `minijinja`); capability settings are only checked to be objects with clean
  strings (no `jsonschema`, no `notice` settings schema: undefined in the SPEC). See "S2" above.
- The outbox (adapter events in the same transaction) is not built: it needs `describe` (phase 3).
- Surfaces, identity (proxy headers, socket, tokens), the `place import` command and `PUT import/<source>`, CLI, hosts, adapters, MCP: not started.
- The crate is not a workspace member in the commits of this branch (the team-lead adds the member line in the merge); I build with that one line as an uncommitted change to the root `Cargo.toml` and do not commit it or `Cargo.lock`.
- Not run: workspace-wide tests, `cargo fmt` (not asked, not run).
