---
id: a-red-test-stops-a-step-only-where-it-protects-a-confirmed-durable-property
title: A red test stops a step only where it protects a property the operator confirmed as durable; every other red test is reported and the step goes on
date: 2026-12-16
status: proposed
---

# A red test stops a step only where it protects a property the operator confirmed as durable; every other red test is reported and the step goes on

Proposed on 2026-12-16, after the decision of the operator of the same day, which this draft states for procession's
gates. It is not accepted until the operator accepts it.

The operator's words, for every gate in the city, verbatim:

"1. A red test or check stops a step only where it protects a property the operator confirmed as durable (or the mayor
where it works out such a decision) and the step changes or relies on that property. Name that list per gate.
2. Every other red test is reported (in the run's output and to you), repaired as ordinary work, and the step goes on. It
is no reason to hold a release, a landing or a run.
3. Apply it now to procession rc7: the tests that were red today (the broker test, the swift/PresenceDenied test,
ssh_keygen through pledge, sweep-flow-signals, flow-p-ledge-run, flow-p-reserve-first-backup-run) do not block the
release; they are reported and repaired. Change release.sh accordingly ..."

## Context

On 2026-12-16 the candidate of rc7 was held by six red tests, none of which protects what a release pushes, builds or
signs. Each held the whole release: `ci/package/release.sh` made every red step of the Mac's tests a STOP, and
`build-mac.sh` made a red workspace test a STOP too.

## Decision

A gate of procession has a list of the properties it stops for. A red test or step stops the gate only where the list
names it. Every other red test is reported and the gate goes on:

1. The list is one file beside the gate's script, named in the script's head. Each entry names the property as the
   workspace names a check, and the sweep step or test that protects it.
2. A red test outside the list is printed in the run's output with the failing tests and the log, under a head line that
   says it does not stop the run; kept in a file beside the run's log; written into the record that tells a later run and
   the next script not to run the tests again; listed again before any question the run asks and in its last lines; and
   mailed or pasted to the mayor, who files it as ordinary work.
3. A step that does not end within its limit is treated as its step is: reported, or a stop where the list names it.
4. What is no test of a property stays a stop: a compile, a candidate's own checks, a dry run's result, the typed answer.
   They are the step itself.
5. The list is set by the operator, or by the mayor where it works out a decision of the operator that a tag is the
   operator's. An agent adds no line.

## Consequences

For `ci/package/release.sh` (the release script, step 3) the list is `ci/package/release-gate.list`: the steps that test
the release path itself, `release-script-test`, `package-mac-tests`, `package-scripts-tests` and `clock-test`. The
workspace tests, `holder-tests`, `reserve-engine`, `mac-apps`, the tests of `ci/linux` and `ci/sweep` and every flow test
of a hand script are reported and do not stop. `build-mac.sh` reports a red workspace test the same way and goes on, and
stops only for test programs that do not compile. The checks are
`a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on` and
`a_red_test_of_the_gates_list_stops_before_anything_is_pushed`, both in `ci/package/tests/release-test.sh`.

The rule holds in the container's build likewise: the Linux job of `.github/workflows/release.yml`, through
`ci/package/build-in-container.sh`, runs the workspace tests and the engine's tests, reports a red one at the end of its log
and in the run's summary, and goes on to make the archive and the wheel, in the dry run and in the run of a pushed tag. No
test there is on the gate's list: the tests of the release path itself run on the Mac in step 3 of `release.sh` and at the
landing. What is no red test still ends the build: the clone, the fetch, a test program that does not compile, `package.sh`
and `wheel.sh`. Before this, a red test there failed the job, so `publish` did not run: in the dry run that held the release
for a test outside the list, and in the run of a pushed tag it left a tag without a release, which cannot be taken back.

The landing sweep (`ci/sweep/sweep.sh --since`) is not changed by this draft.
