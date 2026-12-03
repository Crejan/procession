---
id: a-crash-of-an-adapter-is-a-failure-not-a-refusal
title: An adapter's exit 1 is a refusal only with its reason; a crash is a failure
date: 2026-12-03
status: accepted
---

# An adapter's exit 1 is a refusal only with its reason; a crash is a failure

## Context

An adapter of place answers with an exit code: 0 done, 1 refused (stdout
`{"message": ...}`, shown as the reason), 2 it cannot reach its target now,
anything else, a signal or the time limit: failed
(`crates/p-lace/SPEC.md`, 7.2). A Rust adapter that panics ends with 101:
failed.

An exception that a Python program does not catch ends it with exit 1. The
core reads every exit 1 as a refusal and, without a reason on stdout, shows
"no reason given" (`crates/p-lace/src/adapters.rs`, `Outcome::Refused`). So
a bug in a Python adapter reads as the adapter's deliberate no:

- on `act`, the person sees `adapter-refused` instead of `adapter-failed`;
- on `event`, the row needs attention at once, with no retry, where a
  failure would be tried again with backoff (7.3). Under the proposed
  [a-refused-event-needs-attention-and-an-administrator-may-set-it-aside](../../crates/p-lace/adr/a-refused-event-needs-attention-and-an-administrator-may-set-it-aside.md),
  exit 1 on an event means "never", and an administrator may set the row
  aside in that belief.

A shell adapter has the same gap: under `set -e` a failing command ends the
script with that command's code, often 1.

`crates/p-ermit-py/SPEC.md` (section 5) states the gap and leaves it to the
adapter: "an adapter catches what it did not expect and ends with another
code", as `tests/dummy_adapter.py` does. The package's `refuse` always
writes the reason.

### Options

| Option | A Python adapter that crashes | What it costs | What it protects |
|---|---|---|---|
| **A. As built** | refused, "no reason given", unless its author catches it | Nothing | Nothing beyond the warning; every author must remember it, and a shell adapter has no warning at all |
| **B. A run helper in the binding** | failed (exit 3, the traceback on stderr) if the adapter is run by `p_ermit.adapter.run(main)`; refused otherwise | One function in the package, its line in the SPEC, the README and the dummy adapter use it | Python adapters that use it. Not one that does not, not a shell adapter |
| **C. The core reads exit 1 without its reason as failed** (recommended) | failed: no `{"message": ...}` on stdout | One branch in the core where exit 1 is read; 7.2 says it; a refusal without a reason, valid today, becomes a failure | Every adapter in every language: a refusal is what carries a reason. It needs no author to remember anything |

`sys.excepthook` is no option: Python still ends with exit 1 after it, and
ending the process from inside it skips `finally` blocks and flushing.

## Decision

Decided by the operator on 2026-12-03, option C ("C, the core reads exit 1
without a message as a failure, in every language").

- Exit 1 with a `{"message": ...}` on stdout is a refusal, with that
  message as its reason.
- Exit 1 without one (no output, output that is not JSON, no `message`) is
  a failure, as any other code: on `act` the caller sees `adapter-failed`,
  on `event` the row is retried with backoff and then needs attention.
- The Python package changes nothing; its warning in section 5 goes, and
  the dummy adapter may keep its own catch.

## Consequences

- An adapter author has one rule: a refusal says why. `refuse` in the
  Python package and `Answer::refused` in `p-lace-adapter` already do.
- A crash on an event is retried up to `adapter_retries` before a person
  is asked, and is shown as failed, not refused; it is never set aside as
  a "never" by mistake.
- An adapter that today exits 1 on purpose without a reason gets its
  refusal retried and shown as failed. No adapter or test of this
  repository was found that does (the two dummy adapters and the tests that
  write `exit 1` give a reason).

### What it changes

- `crates/p-lace/SPEC.md` 7.2: "1 refused (stdout `{"message": ...}`...)"
  gains "; exit 1 without it is a failure".
- `crates/p-lace/src/adapters.rs`: where exit 1 is read, no message is
  `Outcome::Failed`.
- `crates/p-ermit-py/SPEC.md` section 5 and the README: the warning goes.

### Not verified

- Whether the `dcv` adapter, which lives in fundament, ever exits 1
  without a reason: not looked at.
- Nothing was run.

## Corrections

- 2026-12-03: under Decision, "on `event` the row is retried with backoff and
  then needs attention" no longer holds. The verb `event` and its ordered
  rows are replaced by `reconcile`: a failed call is retried with backoff,
  and after the last try `status` decides whether the target matches the
  register
  ([`place-reconciles-a-resource-with-the-register`](place-reconciles-a-resource-with-the-register.md)).
  The decision is unchanged and holds for `reconcile`: exit 1 without a
  message is a failure.
