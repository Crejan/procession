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

## Rules I had to fix (SPEC is silent or contradicts: see the questions sent to the team-lead)

Built with these defaults; each is a one-place change.

1. An administrator (resource's or server's, or root) may reserve without being in `reserve_groups`; capacity and
   `max_until` apply to them.
2. `held`: exclusive resource taken, or the person already holds a place. `full`: capacity above 1 and no place.
3. Hand-over target: seen, in `reserve_groups` by the groups last asserted (cache), holds none; old holder holds
   nothing afterwards; the new holder is removed from the sharees.
4. Adopt: administrator of the resource; the holder need not have been seen, and is recorded as a person.
5. Retire keeps open reservations; reason `retired` exists in the enum and is not used. `ui` resources can be
   un-retired.
6. Expiry: every operation first runs `expire(now)` (its own transaction), so an over reservation is released as
   `ended`, by `server`, before any check. `until == now` is over.
7. `until`: must be after now and at most `max_until` ahead, for everyone including administrators and extend;
   `None` (open-ended) is always allowed.
8. A host actor (`only_resource` set): reserve and release of that resource only, never an administrator even if the
   groups it names include admin groups.
9. Share/unshare are idempotent and write no event when nothing changed; share is all or nothing; at most 32 sharees.
10. Login/group charset: 1-64 chars, no control/bidi, no whitespace, none of `, : /`. Labels at most 32, key 63 chars,
    value 200; links at most 32; capacity 1..=1000; JSON depth 8. All are proposals.
11. A `note` edit and every resource change append an event. `see` (person cache) writes no event.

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
- The crate has no `[workspace]` member line yet (root `Cargo.toml` is not mine). I built and tested it with a
  temporary `[workspace]` table in the crate's own `Cargo.toml` and a target directory in `$TMPDIR`, and removed the
  table before committing; the commit therefore builds only once `crates/p-lace` is a workspace member.
- Not run: workspace-wide tests, `cargo fmt` (not asked, not run).
