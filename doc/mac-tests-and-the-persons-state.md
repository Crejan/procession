# Tests on a person's Mac reach only state of their own

*Explanation.*

Step 3 of `ci/package/release.sh` runs every test that a Mac can run with nobody at the keyboard, on the Mac of the
person who makes the release. That Mac holds the person's own pledge, preserve, keys, keychain, home and running
programs. A test that starts on such a Mac must not ask, read or change any of it: a test run is not a use of the
person's account.

## The rule

A test names the place of every piece of state it uses, and that place is of the test's own: a temporary directory made
for the run, a stand-in for a program of the system, a model of what the program would ask. Where a program of the
workspace takes its state from the account (the user database's home, `HOME`, `$TMPDIR` as the system gives it, a socket
whose place the system fixes), a test does one of three things:

1. gives it the option that names its state (`pledge --state-dir ... --socket-dir ...`, `preserve --config ...`), or the
   home and the temporary directory of the run;
2. runs the part that asks in process, against a stand-in for the other side (preserve's questions to pledge's
   `control.sock` are asked of a model of pledge on a Mac);
3. is stated as Linux's, with the Mac's form of the same property tested beside it where the product differs by design.

Where the product has no seam for one of these and the place would be reachable in a release build as well, it is a
question for the designer, not for the test.

What a test does not put right by naming it: a hand test that asks the person for something is not run in step 3 at all;
it is the hand session's.

## What the guest checks

`sh ci/sweep/sweep.sh` runs `python3 ci/sweep/state.py` in every landing check and in the full set, and its own test
`ci/sweep/tests/state-test.sh` where a file under `ci/sweep` changed. The check holds, in the test code and the test scripts
the way `ci/sweep/waits.py` finds them:

- a call that gives a place the product fixes or takes from the person's account (`Paths::resolve(None, ..)`,
  `Targets::of_this_system`, the user database, `HOME`);
- a program of the system that acts on the person's account, started by name or by path (`security`, `codesign`,
  `launchctl`, `sudo`, `logger`, ...), a call of the product's writer of the system log (`Syslog::new(`), and a daemon of
  the system started as the person (`sshd`);
- `pkill` or `killall` with a name and no variable;
- a program of the workspace started without the options that tell it where its state is;
- a Swift test that calls the keychain;
- a copy of a program of the system (`cp`, `install`, `ditto`, `rsync`, `dd`, Rust's `fs::copy`, Swift's `copyItem` of a
  program found by `command -v` or `which`, or under `/bin`, `/usr/bin`, `/sbin` or `/usr/sbin`): a Mac ends a copy of one
  of its programs at its start, so a stand-in that is one is dead before the script under test looks at it. A stand-in is a
  link to the program (`ln -s`), a script of the test's own, or a copy of a file of the test's own;
- git's configuration of the account: `ci/sweep/sweep.sh` exports `GIT_CONFIG_GLOBAL=/dev/null` and
  `GIT_CONFIG_NOSYSTEM=1`, and a test script that gives it back is refused.

Each such place is mended or is a line of `ci/sweep/state.list` with the reason it does not reach the person's state. A
new one fails the landing check; a listed one that is gone fails it too. The head of `ci/sweep/state.py` says what the
check cannot see: what a program does by its own defaults while the test names the options it asks for, what a helper in
another file does, a stand-in that is missing, the person's tool caches, the network.

## What stays open by nature

Whether a Mac asks the person for a firewall or a privacy prompt for a program the test starts, and what a tool of the
system writes to a log of the system, cannot be read from a test. They are found by reading the product, and by the Mac's
own run of step 3.

One route to the system log is held, and by a count, not by reading. `probe` writes a line to the system log
(`/usr/bin/logger`, tag `probe`, with the login of `SUDO_USER`) for every call of its dispatcher, a refusal at the entrance
included, and a line from a test is a false entry in the audit trail of whoever runs it. So no test starts `probe` in a way
that reaches the system log:

- a call of a verb carries `PROBE_TEST_SANDBOX` (a build with `test-verbs`: the audit lines, the locks and the root check
  move into a directory of the test), or `PROBE_TEST_AUDIT=<file>` (the same build: only the audit lines move into the file;
  the root check stays, so only a refusal at the entrance can be had with it);
- the build a workspace round runs, which has no `test-verbs`, is never run for a verb: what it must not know is checked in
  its bytes (`a_release_probe_knows_no_test_hook` in `crates/p-robe/tests/cli.rs`: no `PROBE_TEST_`), and a refusal outside sudo
  is pinned in process, with the audit sink a file (`a_verb_outside_sudo_is_refused_at_the_entrance_with_its_exit_code_and_message`);
- the step `probe-syslog` of the sweep (`ci/sweep/probe-syslog.sh`; Linux; `no_test_of_probe_writes_to_the_system_log`) runs
  p-robe's tests in both builds with a stand-in that counts its calls over `/usr/bin/logger` in a mount namespace of its
  own, and fails on one call. It cannot run the tests that start pledge or check that the system's directories are root's
  (a namespace without root shows them as nobody's); the script says which. What only a Mac shows is its own `logger` and
  its log: step 3 there runs the workspace round, which holds the byte check and the in-process test, and the Mac's
  `/usr/bin/logger` is the path the product starts.
