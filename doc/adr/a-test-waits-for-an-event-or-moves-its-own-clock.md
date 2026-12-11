---
id: a-test-waits-for-an-event-or-moves-its-own-clock
title: A test waits for an event or moves its own clock, never for the machine, so that a fault shows in a local run; the release keeps one dry run on GitHub
date: 2026-12-11
status: accepted
---

# A test waits for an event or moves its own clock, never for the machine, so that a fault shows in a local run; the release keeps one dry run on GitHub

Accepted on 2026-12-11 by the operator.

The operator's words: "wir machen nur einen github lauf. die tests sollten so
sein, das fehler auch schon bei lokalen läufen auffallen." In English: we do
one GitHub run only; the tests should be such that faults show in local runs
already.

On the release, the operator's answer of the same day: `ci/package/release.sh`
keeps one dry run on GitHub, and no command of its own repeats the dry run.

## Context

Three dry runs on GitHub were red from one class of fault: a test whose result
depended on how fast the machine was (preserve's schedule, pledge's record,
pact's TLS reload). The repeated runs in the guest reproduced none of them.

## Decision

A fault must show in a local run, not only on a slower or busier machine. A
test whose result depends on the machine's speed is itself the fault: it waits
on a clock, polls with a deadline or races a writer. It is mended by its cause,
with an explicit signal, a clock the test moves or a half-written state set up
on purpose, not with a longer limit or more repetitions.

1. A test waits for an event, never for time to pass: a message, a signal, a
   line of output, a state a writer made visible in one step. No sleep "until
   it has happened", no poll that ends in a verdict when its deadline passes.
2. A hang guard is allowed. It is a ceiling whose only effect is to turn a wait
   that never ends into a failure that names what was waited for. A crate has
   one helper for it (its testing module or `tests/common`; for the hand
   scripts' tests, their shared script) with one generous value, never tuned
   per test. A test does not pass or fail differently because the guard is 60 s
   or 600 s. Where a state appears with no message, the helper looks again and
   again under the guard; that pause is the helper's own. A ceiling around a
   whole run that holds several guarded waits may be a multiple of the value.
3. Where time is the subject (a deadline, an expiry, a silence limit, a grace
   period), the test moves a clock of its own. It does not wait in real time
   and asserts nothing on elapsed real time. Product code takes its clock
   through the seam its crate has; a crate without one gets the same shape. No
   environment variable, file or build feature sets a clock in a release build.
4. "Nothing happens" is shown by order, not by a sleep: after the thing that
   must not happen had its chance, a later event the test itself causes is
   seen, and the forbidden one was not seen before it.
5. A half-written state is set up on purpose and held while the reader looks,
   not hoped for by racing a writer. The same holds for the order of two files'
   times: they are set, not waited for.
6. Where the other side is a real program or the kernel and its time cannot be
   moved (sshd starting, a child's exit), the test waits for that side's own
   event under the hang guard.
7. What cannot be brought under 1 to 6 is named, with its reason, in
   `ci/sweep/waits.list`.

Points 2 and 5 say more than the rule as it was first worked out: the looking
again under the guard, the multiple around a whole run and the files' times
came out of mending the tests.

## Consequences

`ci/sweep/waits.py` is the check
`a_test_waits_for_an_event_or_moves_its_own_clock_never_for_the_machine`; the
sweep runs it as the step `waits`, in the full set and at every landing. It
finds the real-time waits in test code and test scripts. Each is the hang
guard or has its line in `ci/sweep/waits.list`, and a line whose wait is gone
fails. The script's head says what it cannot see.

A hand script and a driver that a person runs against the real system are no
tests: they wait for the person. The list takes each such file as a whole
(`hand`). Their tests against stand-ins are tests and follow the rule.

A line `owed` takes a file that is still to be mended. A release candidate has
none: `ci/linux/overlay-run.sh --candidate` runs the check with `--candidate`,
which refuses them.
