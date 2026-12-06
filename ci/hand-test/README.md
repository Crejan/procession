# Hand checks that need a Mac

*Runbook.*

A hand check here is one script with its checks, an `--undo` and one record, run
by the operator on a Mac. The record lands in
`~/procession-archives/hand-checks/`. What a script cannot show is said at the
top of the script itself. The checks of `p-ledge` that have a page of their own
are in `crates/p-ledge/mac/hand-test/`.

- `pty-check.sh`: the tests of `p-ermit` and `p-ledge` that need a pseudo-terminal,
  built and run in a person's session with the session's own `TMPDIR`. They must
  end by themselves and leave nothing behind.
- `ci/hand-test/tests/pty-check-test.sh`: the tests of the script's own flow, against a
  stand-in for `cargo`; they run on any system. They show nothing of `cargo`, a
  pty or macOS.

```
sh ci/hand-test/pty-check.sh --commit COMMIT [--heavy PATH] [--stall SECONDS]
sh ci/hand-test/pty-check.sh --undo
sh ci/hand-test/tests/pty-check-test.sh
```

Run `pty-check.sh` in a terminal of the logged-in session (not over ssh), in the
checkout that is on `COMMIT`, with no other test run of `p-ledge` at the same
time. It exits 0 when every step is as expected, 1 when a step differed, the run
was stopped or something is left, 2 when it could not start. It prints the path
of its record last; send that file back. A run that stops leaves nothing but
`target/` and the record; if it says something is left, `--undo` takes away what
it listed.
