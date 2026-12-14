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
  `launchctl`, `sudo`, ...), and a daemon of the system started as the person (`sshd`);
- `pkill` or `killall` with a name and no variable;
- a program of the workspace started without the options that tell it where its state is;
- a Swift test that calls the keychain;
- git's configuration of the account: `ci/sweep/sweep.sh` exports `GIT_CONFIG_GLOBAL=/dev/null` and
  `GIT_CONFIG_NOSYSTEM=1`, and a test script that gives it back is refused.

Each such place is mended or is a line of `ci/sweep/state.list` with the reason it does not reach the person's state. A
new one fails the landing check; a listed one that is gone fails it too. The head of `ci/sweep/state.py` says what the
check cannot see: what a program does by its own defaults while the test names the options it asks for, what a helper in
another file does, a stand-in that is missing, the person's tool caches, the network.

## What stays open by nature

Whether a Mac asks the person for a firewall or a privacy prompt for a program the test starts, and what a tool of the
system writes to a log of the system (`/usr/bin/logger` for a refusal of `probe`), cannot be read from a test. They are
found by reading the product, and by the Mac's own run of step 3.
