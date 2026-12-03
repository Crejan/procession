---
id: a-refused-event-needs-attention-and-an-administrator-may-set-it-aside
title: An event an adapter refuses needs attention at once, and an administrator may retry it or set it aside
date: 2026-12-03
status: superseded
superseded-by: place-reconciles-a-resource-with-the-register
---

# An event an adapter refuses needs attention at once, and an administrator may retry it or set it aside

The operator chose none of the options below on 2026-12-03 and directed
that place reconcile each resource with the register in place of a queue
of events. The decision that follows that direction supersedes this draft:
[`place-reconciles-a-resource-with-the-register`](../../../doc/adr/place-reconciles-a-resource-with-the-register.md).

## Context

An adapter answers a call with an exit code: 0 done, 1 refused, 2 it
cannot reach its target now, anything else failed (`SPEC.md`, 7.2). For an
event, 7.3 says what happens on exit 2 and on a failure (retried with
backoff up to `adapter_retries`, then "needs attention") and nothing about
exit 1.

As built, exit 1 on an event marks the outbox row for attention at once,
with no retry (`Core::deliver` in `src/acts.rs`). The order is strict per
adapter and resource, so a row that needs attention holds back the later
rows of that adapter and resource. An administrator of the resource can
have the row tried again from its first try (`Core::retry_delivery`), and
nothing else: there is no way to let it go.

So an event the adapter refuses for good (its target is gone, the host's
helper says no for a reason that does not change) holds back every later
event of that adapter on that resource until the server's database is
edited by hand. With `dcv`, events are `released` and `handed-over`, which
run the release helper (10.2): one refused release stops the seat
following the reservation on that workstation for every later holder.

The rule the outbox rests on stays: the reservation is never rolled back
because an adapter failed; the register says who holds the resource, the
adapter's state says what it could do about it (7.3). Delivery is at least
once, and an event carries the reservation before and after, so an effect
must bear repeating.

### Options

| Option | Exit 1 on an event | What it costs | What it protects |
|---|---|---|---|
| **A. As built** | needs attention at once; later rows wait; only a retry | Nothing to build | Order: nothing later reaches the adapter while an earlier change is not done, and a person sees every refusal. A refusal for good blocks the resource's later events of that adapter with no way out but the database |
| **B. As built, and an administrator may set a row aside** (recommended) | needs attention at once; later rows wait; an administrator of the resource retries it or sets it aside, which removes the row, is recorded as an event with who did it and the row's error, and lets the later rows go on | One action beside the retry (a button, a route, an event kind) | Order and a person seeing every refusal, as A; and a way out that a person chooses and the history records |
| **C. Treated as a failure** | retried with backoff, then attention, as exit 2 | Nothing to build beyond the rule | Nothing that A does not; it repeats a refusal five times and shows it minutes later |
| **D. Recorded and dropped** | the row is removed at once and an event "refused by the adapter" recorded; later rows go on | Nothing to build beyond the rule | The resource's later events are never held back. Nobody is asked: a refusal is seen only in the history, and a later event can reach the adapter while an earlier change it refused is not done |

B also answers a refusal after the tries of exit 2 or a failure run out:
the same row, the same two buttons. It does not answer rows of an adapter
removed from the configuration, which no page shows (a separate defect).

## Decision

Proposed: option B.

- Exit 1 on an event means: the adapter will not do this, and a retry
  without a change will not either. Its message is the reason shown with
  the row.
- The row needs attention at once and holds back the later rows of that
  adapter and resource, as built.
- An administrator of the resource may retry it (as built) or set it
  aside. Setting aside removes the row in one transaction with an event
  of a new kind beside `NeedsAttention` that names the adapter, the event, the row's
  error and who set it aside; the later rows then go on in order.
- The same holds for a row that needs attention because its tries ran out.

## Consequences

- An adapter author has a meaning for exit 1 on an event: "never", as for
  an action; "not now" is exit 2.
- Setting aside leaves the target as the refused event left it. The next
  event carries the reservation before and after, and the adapter's status
  shows what is there (`in_use`, `foreign_holder`); for `dcv` a seat left
  held shows as drift (10.3).
- The administration page lists rows that need attention as built; it
  gains the second button.

### What it changes

- `SPEC.md` 7.3: exit 1 on an event, the second action beside the retry,
  the event kind; 11.1: the route beside
  `POST resources/<id>/outbox/<seq>/retry`; "Open questions": the
  third entry goes.
- `src/acts.rs`: a sibling of `retry_delivery` that removes the row and
  writes the event; `src/server.rs`, `src/ui.rs`: the
  route and the button.
- `p-lace-adapter` and the Python binding: nothing; exit 1 is already
  `refused`.

### Not verified

- Whether the seat protocol's release helper refuses for good in any case
  that occurs (it lives in fundament; no DCV host was used).
