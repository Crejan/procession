# p-lace: report on step S1 (the core)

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

## Assumed, for the owner to confirm

Built on defaults where the SPEC is silent or contradicts itself. Each rule sits in one place; "if otherwise" says what
changes. Questions are numbered as in the first report to the team-lead.

| Q | Default built | Where in code | If the owner says otherwise |
|---|---|---|---|
| 1 | An administrator (resource's, server's, root) may reserve without being in `reserve_groups`; capacity and `max_until` apply to them | `Core::may_reserve` (ops.rs) | drop `|| self.is_admin(..)` |
| 2 | `held` = exclusive resource taken, or the person already holds one; `full` = capacity above 1 and no place; added codes `unknown-reservation`, `unknown-person` | `Core::place`, `error::Code` | change the code chosen in `place`; the closed list is the `Code` enum |
| 3 | Hand-over target: seen, in `reserve_groups` by cached groups, holds none; the old holder holds nothing; the new holder leaves the sharees | `Core::hand_over` | delete the group check (option b); or keep the old holder as sharee |
| 4 | Adopt creates a person row for the vouched login | `Core::adopt` | require `tx.person(holder)` to exist |
| 5 | Retire keeps open reservations; reason `retired` unused; `ui` resources can be un-retired | `Core::set_retired`, `ReleaseReason::Retired` | release in `set_retired`; refuse `retire == false` |
| 6 | Every operation first runs `expire(now)` in its own transaction; `until == now` is over | `Core::expire` and the first line of each operation | call it only from the sweep (then a held-but-over reservation blocks until the sweep) |
| 7 | `until` after now and at most `max_until` ahead, for everyone and for extend; `None` always allowed | `Core::check_until` | skip for administrators; forbid `None` |
| 8 | A host actor (`only_resource`) reserves/releases its resource only and is never an administrator | `Core::scope`, `is_admin`, `is_server_admin` | allow admin groups named by a host (security question 9, with the designer) |
| 9 | Share/unshare idempotent, no event if nothing changed; share all-or-nothing | `Core::share`, `unshare` | n/a (behaviour, not a SPEC rule) |
| 11 | Bounds (labels 32, key 63, value 200, links 32, capacity 1..=1000, JSON depth 8, sharees 32, purpose/note 200 as SPEC) and the login/group charset: 1-64 chars, no control/bidi, no whitespace, none of `, : /`. No guess at real logins: strictest | constants and `account` in `validate.rs` | change the constants / `account` |
| 12 | Strings validated at entry with `p_ermit::text::check` | `validate::plain` | (confirmed by team-lead as README's rule) |
| 20 | A note edit and every resource change append an event; `see` writes none | `Core::edit_note` etc. | remove the `log` call |
| 15 | `notice` settings are only checked to be an object with clean strings; no schema | `validate::resource_def` | add the schema when specified |
| 14 | No outbox; adapter events not in S1 | (absent) | phase 3 |

## What was run, and passed

`cargo test` in the crate (39 tests, `tests/core.rs`), under umask 022, 002 and 077; `cargo clippy --all-targets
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

## What was not verified

- **Persistence and real concurrency.** The only store is in memory. "Two people at once" is proven for the rules and
  a mutex-serialised store, not for SQLite `BEGIN IMMEDIATE` or the partial unique index: that needs `rusqlite`,
  which is not in the local registry.
- No time passes in any test (time is a parameter); the 30-second sweep task does not exist yet.
- Link templates are not validated (needs `minijinja`); capability settings are only checked to be objects with clean
  strings (no `jsonschema`, no `notice` settings schema: undefined in the SPEC).
- The outbox (adapter events in the same transaction) is not built: it needs `describe` (phase 3).
- Surfaces, identity (proxy headers, socket, tokens), import, CLI, hosts, adapters, MCP: not started.
- The crate is a workspace member only on this branch (authorised exception, one token in the root Cargo.toml, plus the Cargo.lock cargo wrote offline).
- Not run: workspace-wide tests, `cargo fmt` (not asked, not run).
