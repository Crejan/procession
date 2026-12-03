---
id: place-reconciles-a-resource-with-the-register
title: Place reconciles each resource with the register in place of a queue of events
date: 2026-12-03
status: proposed
supersedes: a-refused-event-needs-attention-and-an-administrator-may-set-it-aside
---

# Place reconciles each resource with the register in place of a queue of events

## Context

As built, a change of a reservation writes one outbox row per adapter that
wants it, with the reservation before and after (`crates/p-lace/SPEC.md`,
7.3; `Core::announce` in `crates/p-lace/src/acts.rs`). Section numbers
without a file name are those of that SPEC. A worker takes the rows of an
adapter and resource strictly in order, retries exit 2 and failures with
backoff up to `adapter_retries`, and marks a row "needs attention" when the tries run
out or at once on a refusal. A row that needs attention holds back every
later row of that adapter and resource until an administrator has it tried
again (`Core::retry_delivery`); there is no other way out but editing the
database.

The draft
[`a-refused-event-needs-attention-and-an-administrator-may-set-it-aside`](../../crates/p-lace/adr/a-refused-event-needs-attention-and-an-administrator-may-set-it-aside.md)
offered four answers to a refused event inside that queue. The operator
chose none of them on 2026-12-03 and gave this direction: reconcile instead
of a queue of events, as fundament converge does.

1. A later state replaces an earlier one that has not gone through. When
   Ben takes ws07 over while the release of Anna still waits, the adapter
   only has to make "Ben holds ws07" true, and the earlier row holds
   nothing back.
2. After a refusal, or when the tries run out, the core calls `status`. If
   the target already matches the register, the core closes the row itself
   and records that in the history.
3. Only a mismatch between target and register needs a person: shown as
   "the resource differs from the register", with the reason, and tried
   again until it matches. Nobody edits a database.

Every adapter already offers `status` (7.2). This draft states what follows
from the direction for the core, the contract, the dummy adapters and the
Python binding, and what the direction left open as the operator answered it.
The section numbers and the code named in this Context are those of place
before the change.

What stays from 7.3: the register is the one truth; a reservation is never
rolled back or held up because an adapter failed. The mark is written in
the transaction of the change, so nothing is lost while the server stops or
an adapter is broken. A call can reach an adapter twice. A `reconcile` and
an `act` of one adapter and resource never run at once.

## Decision

Proposed. The operator answered the three points the direction left open on
2026-12-03: "Q1: A, status reports differs. Q2: A, every call carries the
last applied state. Q3: A, events stays a filter." So:

- **How the core learns that the target matches (Q1):** a required member
  `differs` in every `status` answer. The adapter alone knows its target, and
  the reason is in its own words. Not chosen: deriving it from
  `foreign_holder`, by which an adapter whose target differs in another way
  could not say so, and a seat Anna still holds after her release would read
  as drift with an "adopt" for her.
- **What a call carries (Q2):** beside the register's state, the last state
  the adapter was in step with, `applied`. By it the adapter tells a seat the
  register ended from one the register never had (10.3). Not chosen: the
  register's state alone, by which making it true would end a drifted seat
  unasked.
- **Which changes call an adapter (Q3):** those it asks for; `events` stays a
  filter, and another change moves `applied` while nothing waits. Not chosen:
  every change calls `reconcile`, one process and for `dcv` possibly one SSH
  per reserve.

What follows from these answers without a further decision:

- **A row that does not exist yet starts in step with the register as it
  stood before the change that makes it.** This is the case of a capability
  added to a resource that is already held, and of an adapter newly
  configured. `applied` is then the open reservations before that change,
  never `null`. It is the rule the migration below already applies to every
  resource and adapter with nothing waiting, and it is what Q2 asks
  `applied` for: telling a seat the register ended from one it never had.
  With `null`, the first release the adapter asks for would find the
  holder's seat named by neither state and leave it as drift, although the
  register had it. Not chosen: `null` before the first change, as built.
- **Every resource that differs is listed, retired ones included**, on the
  administration page and by `state=differs`. A retired resource keeps its
  open reservations until they are released (`crates/p-lace/SPEC.md`, 4),
  and the release of its last holder is a change like any other; if that
  differs, nobody holds the resource any more, so no other list would show
  it.

### What the core holds

In place of ordered event rows, one row per resource and adapter
capability (a table of its own; the outbox table goes):

| Member | Meaning |
|---|---|
| `resource`, `adapter` | the key; one row, never more |
| `applied` | the open reservations of the resource the last time the adapter was in step with the register, as the call sends them |
| `generation`, `wanted` | `generation` counts the changes of the resource the adapter wants; `wanted` is the generation the adapter was last in step with. The row is in step when they are equal |
| `state` | `in-step`, `pending` (a change waits), `differs` (the core found the target not as the register asks) |
| `since` | when the row left `in-step` |
| `tries`, `next_at` | as built: backoff from 5 s to 5 min, up to `adapter_retries` (default 5) |
| `error`, `log` | how the last try ended; the adapter's standard error of that try, for administrators only |

- A change the adapter wants (its `events`) raises `generation`, sets
  `pending` (unless the row `differs`, which it keeps) and `next_at` to
  now, and sets `tries` to 0, in the transaction of the change. A change it
  does not want, while the row is `in-step`, sets `applied` to the new
  state and calls nothing.
- There is nothing to order and nothing to hold back: whatever happened
  before, the next try sends the state of the register at that moment.

### When the adapter is called, and what then

1. **A try.** In one transaction the core reads the open reservations of the
   resource and the row's `generation`, then calls `reconcile` (below) with
   them and `applied`.
2. **Exit 0.** The core sets `applied` to what it sent and `wanted` to the
   generation it read. If no change came in meanwhile, the row is
   `in-step`; if one did, it stays `pending`, due at once, with `tries` 0.
   The status cache of the resource is dropped, as built.
3. **Exit 2 or a failure** (7.2, and
   [`a-crash-of-an-adapter-is-a-failure-not-a-refusal`](a-crash-of-an-adapter-is-a-failure-not-a-refusal.md)):
   tried again with backoff while tries are left.
4. **A refusal, or the tries have run out.** The core calls `status` with
   the same reservations and `applied`.
   - **It matches**: the core closes the row as in 2 and records
     `Matches` in the history with "found by status" and the call's error.
   - **It differs, or `status` gives no answer** (fails, refuses, times
     out): the row is `differs`, with the reason from `status`, else
     `status`'s failure, and beside it the error of the call. It is tried
     again every 5 minutes (the longest delay) without end, steps 1 to 4
     each time, until a try ends with exit 0 or `status` finds that it
     matches. A new change resets the delay to its first step.
- An administrator of the resource may have a `pending` or `differs` row
  tried at once ("Try now"). Nobody can close a row by hand: it closes when
  the target is as the register asks.
- A try cut off by a stop of the server counts as none, as built.

### What "matches the register" means

A `status` answer gains one member, `differs`: `null` when the target is as
the call's `reservations` ask, as far as this adapter is concerned; a text
when it is not, saying how ("seat still held by anna, who released ws07").
The text keeps the text rule of 7.2 and is shown escaped where it breaks
it. Drift stays `foreign_holder` (10.3), not `differs`: something on the
target that neither `reservations` nor `applied` names is not the adapter's
to change, and a person decides it (adopt or stop).

### What the adapter is sent

The verb `event` becomes `reconcile`. Its input: `resource` (with this
capability's settings), `reservations` (the open ones now, as in `status`),
`applied` (the open ones the last time the adapter was in step; for a row
that did not exist yet, those before the change that made it). It is not told which changes came between: a handler
that read them would depend on an order the core no longer keeps. `status`
gets `applied` too, so that both answer the same question about the same
two states.

The answer to `reconcile` is `{}`, as the answer to `event` is today.
Exit codes keep their meaning: 0 the target is as `reservations` asks, as
far as the adapter may make it; 1 with a message, it will not; 2 it cannot
reach the target now; anything else failed.

### What the history records

- `Differs` when a row becomes `differs`: the adapter, the reason, the
  call's error. Once per mismatch, not per try.
- `Matches` when a row closes through `status` ("found by status", after a
  refusal or after the tries ran out), and when a `differs` row closes by
  exit 0 ("by the adapter").
- Nothing for a `pending` row that closes by exit 0, as built today for a
  delivered row.
- No new `NeedsAttention`; the kind stays readable for the events already
  recorded, which are append-only.

### What the pages, the API and the command line show

- **Resource page**, in the panel of the capability: `pending` as "Not yet
  in step since ...", with the tries and the last error (muted, as built);
  `differs` as "Differs from the register since ...: <reason>", the error of
  the last call, the time of the next try, and for administrators the
  standard error and "Try now". It is shown to everyone who sees the
  resource, as the rows are today: the holder learns that the seat of the
  last holder is not yet released.
- **List**: a mark "differs" on the card, as drift has one; `state=differs`
  as a filter of `GET resources`.
- **Administration page**: the resources that differ, retired ones
  included, in place of the events that need attention.
- **API**: the panel's `outbox` list becomes one object `sync` (`state`,
  `since`, `tries`, `next_at`, `reason`, `error`, `log` for
  administrators; `reason` is `null` unless the row `differs`);
  `POST resources/<id>/outbox/<seq>/retry` becomes
  `POST resources/<id>/adapters/<capability>/retry`.
- **Command line**: `place show` prints the row as the page does.

### What of the outbox as built goes and stays

| Goes | Stays |
|---|---|
| one row per event, its `seq` and the strict order per adapter and resource | the mark written in the transaction of the change |
| the payload with `before` and `after` per row | a row for an adapter that is not described at that moment, so a broken adapter misses nothing |
| `attention` and the hold-back of later rows | the worker per adapter, `backon`, the delays, `adapter_retries`, the 5-minute cap |
| the retry by `seq` | a try at once by an administrator, now per adapter and resource |
| new `NeedsAttention` events | delivery at least once; an `act` and a `reconcile` never at once (`turn`) |
| exit 1 as "needs attention at once" | a try cut off by a stop counts as none |

When the adapter leaves the configuration or the resource loses the
capability, the row is removed and nothing is recorded: there is nothing
left to be in step with. (Today such rows stay and no page shows them.)

The migration of the database turns each adapter and resource with rows in
the outbox into one `pending` row whose `applied` is the `before` of its
oldest row, and gives every other resource and adapter an `in-step` row
whose `applied` is its open reservations.

### What an adapter author must guarantee

1. `reconcile` makes the target as `reservations` asks from whatever it
   finds there. It relies on no earlier call having reached it and on no
   order of changes.
2. It changes only what `reservations` or `applied` names. What neither
   names it leaves alone and reports as `foreign_holder` (for `dcv`, 10.3:
   a seat the register never asked for).
3. It bears repeating: the same call twice leaves the target as once.
4. It ends with 0 only when the target is as asked, as far as it may make
   it.
5. `status` answers `differs` against the same two states: `null` exactly
   when a `reconcile` with them would have nothing to do.

For `dcv` (10.2) the handler reads: a seat held by a login that `applied`
names and `reservations` does not (as holder, sharee or reservation login)
is released with the release helper; a seat held by a login of
`reservations` is left; a seat held by a login neither names is drift and
left. "Ben holds ws07" then needs no step of its own: the new holder starts
their own desktop, as 10.2 says.

### What changes in the contract, the dummy adapters and the binding

- `p-lace-adapter`: `Verb::Event` and `Call::Event` become `reconcile`
  with `reservations` and `applied`; `Call::Status` gains `applied`;
  `StatusReply` gains `differs`; `read_event` becomes `read_reconcile`.
  `describe` keeps `events`. `schema_version` stays 1: no adapter
  outside this repository handles events yet (fundament's `agent/main` was
  searched for an event handler of place on 2026-12-03 and none was found).
- `place-dummy-adapter` and `crates/p-ermit-py/tests/dummy_adapter.py`:
  `reconcile` in place of `event`, ending as `event.exit` says today; their
  `status` answers `differs` from a value in their state directory, so a
  test can make the target differ and match again.
- The Python binding (`crates/p-ermit-py/SPEC.md`, section 3): a call has
  `applied` in place of `event`, `before` and `after`; nothing else.

### Open: a reservation made and ended while a row is not in step

A change the adapter does not ask for moves `applied` only while the row is
`in-step`. So a reservation opened and closed while the row waits or
differs, by changes of which the opening is not one the adapter asks for,
is in neither state the next call carries. For `dcv`, which asks for
releases only: Anna's release differs (or still waits); Ben reserves,
starts his desktop and releases. The next `reconcile` gets
`applied` = [Anna], `reservations` = []; Ben's seat is named by neither and
is left as drift, with "adopt" offered for it.

- **A, as Q2 reads:** `applied` stays the state of the last time in step.
  Costs: a person stops each such seat; while a release differs for long
  (a broken release helper), every holder after it who starts a desktop
  and releases leaves one, and the page calls a seat the register had one
  it never had. Protects: the literal meaning of `applied`.
- **B, `applied` also gathers:** while a row is not `in-step`, every change
  adds the reservations open after it to `applied` (by identifier, as they
  stand after the change, so holder, sharees and reservation logins), and
  so do changes that come while a try runs; an exit 0 sets it to what was
  sent plus what came during the try. `applied` then means "what the
  register held open since the adapter was last in step". Costs: the core
  keeps what came during a try beside what it sent; `applied` grows by the
  reservations made while a row differs, which ends at the next exit 0 or
  match. Protects: Q2's purpose; guarantee 2 stays as written.

Recommended: B. Q2 was chosen so that the adapter can tell a seat the
register ended from one it never had; under A that fails exactly while a
row differs, which is when people look at it. Not offered: making every
change while a row is not in step one the adapter asks for; that helps
only when the tries succeed, not when the row differs, and costs the calls
Q3 declined.

## Consequences

- No row holds back another: a refused release of Anna does not stop the
  seat from following later holders.
- A refusal is no longer the end of a row: it is followed by `status`, and
  a target that is already right closes the row without a person. A
  target that is not right is shown, with the reason, to everyone who sees
  the resource, and tried every 5 minutes until it is.
- An adapter author writes one handler that makes a state true, not a
  handler per event.
- The sentence "on `event` the row is retried with backoff and then needs
  attention" of the accepted
  [`a-crash-of-an-adapter-is-a-failure-not-a-refusal`](a-crash-of-an-adapter-is-a-failure-not-a-refusal.md)
  is no longer true and has an entry under `## Corrections` there; its
  decision (exit 1 without a message is a failure) stands and applies to
  `reconcile` unchanged.

### What it changes

- `crates/p-lace/SPEC.md`: 7.2 (the verb table, `differs`, `applied`), 7.3 rewritten
  after this draft, 7.4 and 11.2 (the panel, the list mark, the
  administration page), 11.1 (the route, the filter), 10.2 (the events of
  `dcv` as a reconcile, as above), "Open questions" (the second entry
  goes), 14 if it names the outbox.
- In `crates/p-lace/`: `src/acts.rs` (`announce`, `deliveries_due`, `deliver`,
  `retry_delivery`), `src/store.rs`, `src/sqlite.rs` (a migration),
  `src/model.rs` (`Delivery`, two event kinds), `src/server.rs`,
  `src/ui.rs`, `templates/resource.html`, `src/cli.rs`, `src/client.rs`.
- `p-lace-adapter`, the two dummy adapters and `crates/p-ermit-py/SPEC.md`
  as above.

### Not verified

- How fundament converge reconciles; this draft follows the operator's
  three points, not that code.
- Whether the `dcv` adapter can see who holds a seat at the moment of a
  `reconcile`: `status` reads the seat protocol's metrics in Prometheus
  (10.2), which may lag the host by a scrape interval. A `reconcile` that
  trusts a stale metric can leave a seat held; the next `status` then shows
  it as differing, and the next try runs again. No DCV host was used.
- Whether the release helper refuses for good in any case that occurs (it
  lives in fundament).
- That the oldest outbox row's `before` is a good `applied` for the
  migration; on a server with no rows waiting, which is the expected case,
  it does not arise.
