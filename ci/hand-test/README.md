# Hand checks that need a Mac

*Runbook.*

A hand check here is one script with its checks, an `--undo` and one record, run
by the operator on a Mac. The record lands in
`~/procession-archives/hand-checks/`. What a script cannot show is said at the
top of the script itself. The checks of `p-ledge` that have a page of their own
are in `crates/p-ledge/mac/hand-test/`.

## The one session at a release candidate

What only a person at a Mac can show is gathered into one command, run on the
Mac, in Terminal of the logged-in session, from the root of the checkout on the
candidate, once the candidate's package is made. That is two commands before it,
from the same directory, which find their values themselves
(`doc/mvp-install.md`, section 2). The session finds its own values too; the key
holder's profile it takes where the build scripts' values name it:

```
sh ci/package/build-mac.sh
sh ci/package/sign-mac.sh
```

Then the session:

```
sh ci/hand-test/session.sh
sh ci/hand-test/session.sh --undo
```

`--rc 2` adds preserve on a Mac, for the second candidate, with whom pledge's
bound key service serves (`crates/p-ledge/mac/hand-test/bound-run.sh`, which
asks nobody) and that preserve's bound key is not on `agent.sock` (in the
setup). `--list` prints only the list and changes nothing.

The script lists each property as owed or covered. A property is covered while
its code is as it was at the commit of its newest clean record in
`~/procession-archives/hand-checks/`; a change of a hand script or page asks for
no new run. It says for how many minutes a person is needed (estimates), asks
once whether to go on, runs what needs nobody, rings, runs the one block that
needs the person, and then again what needs nobody. The record,
`session-` with the commit and the time, has each property, each step's result
and what was not shown; its path is the last line: send that file back. Where a
work directory of a hand script is left on the Mac, a line for each follows it,
`LEFT:` with the directory and the command that removes it; a refusal and
`--undo` end with the same lines. The
parts' own records stay beside it, since the next session measures against them.
The VPN profiles are not part of it: they are shown at a site's first dial.

pledge's app is a part of it (`crates/p-ledge/mac/hand-test/app-run.sh`), with two
properties: that it compiles on a Mac and the front ends' checks pass there,
which needs nobody, and what a person sees and does with it, about 6 minutes (an
estimate). The part builds the app from the checkout and runs it against a
`pledge` of the checkout with directories of its own, so it shows nothing of the
signed app in the package. What the release adds for the installed app has a
property of its own, about 2 minutes (an estimate): the release's `pledge` lets
the installed `pledge.app` in and drops its program signed ad hoc
(`package-run.sh --phase app`, run while the package is installed, before any part
makes a key). It is owed where the code that says who is let in changed. A change to `pledge`'s side of `control.sock` asks for
no new run: the sweep's step `mac-apps` checks that the two understand each
other. Its flow test starts a real `pledge` of the checkout, which has to be
built (`cargo build -p p-ledge --bin pledge`; the sweep's workspace build has
it).

A part that fails does not end the session where another can still run. Keys
that a part could not retire keep the package installed, and the record says
`STILL THERE`; `--undo` runs every part's undo. `ci/hand-test/tests/session-test.sh`
tests the flow against stand-ins on any system and shows nothing of a Mac.

Three parts sign test copies under preserve's identifier (the snapshot helper,
the bound key service, preserve's first backup). They remove them at every end;
a power loss or `kill -9` leaves them in the part's work directory, which the
session names then
(`doc/adr/a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks.md`).
Their tests on Linux, against stand-ins:
`crates/p-reserve/mac/hand-test/tests/helper-run-test.sh`,
`crates/p-ledge/mac/hand-test/tests/bound-run-test.sh` and
`crates/p-reserve/mac/hand-test/tests/first-backup-run-test.sh`.

preserve's first backup and restore
(`crates/p-reserve/mac/hand-test/first-backup-run.sh`) is the one part that runs
against the person's own pledge and preserve, because preserve's key and the
site's target are only there. Before the session, on that Mac: install the
release's package (`doc/mvp-install.md`, section 2), run `pledge setup` with the
site's bundle, send the enrolment file, wait until the administrator has run
`person enrol --in-person` and converged the site, then take the package away
(`sudo sh /usr/local/libexec/pledge/uninstall.sh`: keys and state stay). Without
a backup target the session lists those properties as not shown. The part puts
back what it changes; the repository password and the repository at the provider
stay. Its check of the provider's snapshots needs a snapshot taken after a
backup of an earlier run, so the first session leaves it owed.

## The flow tests in the sweep

A hand script's flow test, in the directory `tests` beside it, runs against
stand-ins and needs nobody. A time limit in one is `time_limit` of
`ci/hand-test/tests/time-limit.sh`: stock macOS has no `timeout`.
`ci/sweep/sweep.sh` runs them, one step
`flow-<owner>-<name>` each, `<owner>` being `ci` or the crate:

- the full sweep: every one, in `ci/hand-test/tests/` and
  `crates/*/mac/hand-test/tests/`;
- `--since <commit>`: where a file in a hand-test directory other than a `.md`
  changed, every test of that directory; `flow-ci-session`, which also checks
  the options and record lines of the real scripts, where a hand script in any
  of those directories changed.

A change of a page that a test reads (`crates/p-ledge/doc/`) runs none of them
with `--since`.

The selected tests run side by side, three at a time, so that the landing check
of a hand script change fits one foreground run of 10 minutes. Measured on
2026-12-07 on the Linux guest (12 CPUs, shared by every build there), with a
built tree and a `--since` change that selects every flow test:

| `--since` sweep | whole run | of it the flow tests |
|---|---|---|
| one test after another | 738 s | 676 s |
| three side by side | 305 s | 231 s |

One after another, in seconds: `session` 188, `setup-run` 153, `run` 86,
`bound-run` 66, `pty-check` 60, `window-run` 33, `package-run` 29,
`first-backup-run` 25, `helper-run` 18, `control-run` 12, `identity-run` 6. The
three longest start first. The tests mostly wait (about 23 s of CPU time in
about 630 s of running them one after another), so the number of CPUs does not
set how many run at once. `session` alone takes 188 s, so a fourth slot could
save at most 43 s of the 231 s. Nothing was measured on a Mac. Since then
`package-run` has the part `app` and takes 60 s alone; the table is from before.

No test is kept in a serial group. A flow test runs beside others, of this run
and of other checkouts: it matches processes and files by its own directory
only, or by a stand-in of its own for `pgrep`, never by a name that another test
or session could carry.

## How a script asks the person

A hand run costs a person's time and attention. A script checks itself whatever
needs no person and asks only what does. A new script follows these rules.

**No value to fill in.** The command a page gives has no angle bracket and no
capital-letter stand-in. What a script can find it finds: the commit is the
checkout's own, shown, and the run stops where tracked files differ; the signing
identity is the keychain's one identity of the kind needed, asked about only
where there are several, and the team is read from it, never written into the
repository. An option for such a value is for a test's stand-ins and for a
script that calls this one.

**A window or a prompt to look at:**

1. **Before it comes**, name what to look at, numbered, at most four things, in
   the words the window or prompt uses (the title as it reads, the labels in
   their order, the buttons), and say how it will end.
2. **Hold it up while asking.** Where the script starts the window and the window
   waits for a press, start it in the background, ask while it is up and only
   then say what to press. Give it 10 minutes; a window that ends before the
   questions are answered is a difference. Where the script cannot hold it (a
   system prompt that ends with the touch, a keychain prompt, one that comes and
   goes by itself), keep rule 1 and ask afterwards.
3. **One thing at a time.** Each question names one item and is answered `y` or
   with what was seen instead.
4. **Drop what was typed ahead** before each question, so that it is not read as
   the answer.
5. **That a window leaves the keyboard alone** is checked by the answer itself:
   the first question asks for `y` without a click anywhere, and the script
   checks that the window was still up when the line arrived.
6. **No screenshot.**

`crates/p-ledge/mac/hand-test/window-run.sh` is the example.

## The checks

- `pty-check.sh`: the tests of `p-ermit` and `p-ledge` that need a pseudo-terminal,
  built and run in a person's session with the session's own `TMPDIR`. They must
  end by themselves and leave nothing behind. What a run left it tells by a mark
  of its own in the names of the test directories (`PL_TEST_RUN`); it lists and
  removes no directory of another run.
- `ci/hand-test/tests/pty-check-test.sh`: the tests of the script's own flow, against a
  stand-in for `cargo`; they run on any system. They show nothing of `cargo`, a
  pty or macOS.

```
sh ci/hand-test/pty-check.sh
sh ci/hand-test/pty-check.sh --undo
sh ci/hand-test/tests/pty-check-test.sh
```

Run `pty-check.sh` in a terminal of the logged-in session (not over ssh), from the
root of the checkout to check, with no other test run of `p-ledge` at the same
time. The run is for the commit the checkout is on: the script prints it and stops
where tracked files differ from it. Its options (`--commit`, `--heavy`,
`--stall`) are for its test and for a script that calls it. It exits 0 when every
step is as expected, 1 when a step differed, the run was stopped or something is
left, 2 when it could not start. It prints the path of its record last; send that
file back. A run that stops leaves nothing but `target/` and the record; if it
says something is left, `--undo` takes away what it listed.
