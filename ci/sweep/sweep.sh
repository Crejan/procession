#!/bin/sh
# Sweep of the checkout this script lies in. One line `<step> exit N` per step, full logs under $TMPDIR/sweep (without
# TMPDIR: a new directory /tmp/sweep.*, named at the start and removed at the end of a green run), exit 1 if any step failed.
#
# The run's temporary directory (the step leaves_nothing_in_the_temporary_directory): every step runs with TMPDIR set to a
# new, empty directory sweep-tmp.* of its own beside the logs, and what is in it at the end of the run is something a
# test or a script made and did not remove: the run prints `leaves_nothing_in_the_temporary_directory exit 1`, names what
# is there with its size, and is red. A hidden name counts (`.tmpXXXXXX` is what tempfile makes). The directory is removed
# at the end of the run, red or green; the logs of a run that made them itself stay when it is red, until the next run of the
# checkout starts. A run ended by HUP, INT or TERM removes it and its sw.* directory (below) as well.
# SIGKILL cannot be caught: it leaves them, and the next run of the same checkout removes them by the paths this run wrote
# to `sweep-run` in the checkout's git directory (`git rev-parse --git-path sweep-run`): those paths and nothing by a
# pattern. That file is the one thing outside them that this script makes. On a Mac, where TMPDIR is long, a test that
# needs a short path (p-ledge's) makes its directory under /tmp, where this check does not look.
#
#   sh ci/sweep/sweep.sh                   the full set, run by the operator before a rollout: the format check, the check
#                                          of how tests wait (the step waits), the check of what a script sets before a
#                                          function call (the step shell-settings), one test
#                                          round over the workspace, the p-reserve engine tests, the checks of mac/apps,
#                                          clippy and the clippy sets below, the Linux check, the Mac check
#                                          (the_workspace_compiles_for_a_mac), ci/linux's tests, the
#                                          tests of the Mac package's scripts, every flow test of a hand script and, on
#                                          Linux, p-robe's run against the real broker and its count of the calls
#                                          of logger. On a Mac the hand session at a
#                                          release candidate runs it, last and with nobody (ci/hand-test/session.sh,
#                                          which reads the line each step prints here)
#   sh ci/sweep/sweep.sh --since <commit>  the landing check: the steps waits, state and shell-settings, whatever changed, the format check and a
#                                          workspace build, then the tests of the crates whose files changed since <commit>
#                                          and of every crate that depends on one of them (below), clippy and the Linux
#                                          check of the changed crates only, and the shell tests and the checks of mac/apps
#                                          below by the paths that changed; docslint alone when only documentation changed.
#                                          It prints the crates whose tests it ran and its wall time
#   sh ci/sweep/sweep.sh --test-steps      prints the names of the steps that are tests and that a Mac runs with nobody:
#                                          what ci/package/mac-dry-run.sh runs on the runner's Mac, the Mac half of the dry run
#   sh ci/sweep/sweep.sh --step <name>     one of those steps alone
#
# Those steps are the full set's test steps (the lints and checks of the sources are not among them, nor what runs on Linux
# only), with two differences. holder-tests is `make test` of p-ledge/mac, the Swift tests of the key holder and the dialog
# program, which the full set does not run: on a Mac only, elsewhere it says SKIPPED. And the workspace round (--step
# test) shows what a passing test printed, so that a test that skips itself is seen, and on a Mac first builds the key
# holder with its fake and the scripted dialog (the step holder-fakes) and requires them (PLEDGE_REQUIRE_SWIFT_HOLDER):
# without them the tests that speak to those two skip themselves. The engine's tests show their skips likewise.
#
# What the tests of --since cover (the step test; ci/sweep/dependents.py reads the manifests): a crate that changed, and every
# crate of the workspace that depends on it, directly or through another crate, by any kind of dependency (dev too) and
# any feature: its tests read what the changed crate writes. A change in p-ermit, which most crates use, runs their tests
# too. A change of Cargo.toml at the root runs the workspace test round, as the full set does, with the
# engine's tests and p-robe's checks below. A change of Cargo.lock alone tests the crates that the lock now resolves
# differently (ci/sweep/dependents.py --lock-since: a crate whose own entry changed, and every crate that reaches a package that
# is new or whose entry changed) and what depends on them; where the old lock cannot be read, the workspace round. Clippy, the clippy sets and the Linux check stay on the changed crates: they
# read the changed crate's own source. A file directly under ci/ runs what reads it:
#   ci/built_from.rs         the crates whose build.rs includes it count as changed
#   ci/clippy-sets.txt       the clippy sets of every crate (the step clippy-sets)
#   ci/docslint_procession.py  docslint check
#   any other file there     the workspace test round: nothing here knows what reads it
# A file in a directory of ci/ is read by the flags below, by its path.
#
# The step the_workspace_compiles_for_a_mac (ci/sweep/mac-check.sh; off a Mac, where it needs the target aarch64-apple-darwin
# installed, else it says SKIPPED; it never downloads) type-checks the workspace's tests and the programs of the Mac archive
# for a Mac, which step 3 of ci/package/mac-dry-run.sh compiles on the runner's Mac: a candidate that does not compile there
# must not reach the operator. It runs in the full set and with --since where a crate, Cargo.toml, Cargo.lock or ci/sweep
# changed. Its script's head says what it cannot show (C and Objective-C, Swift, linking, package.sh's own steps).
# The step clock is ci/package/package.sh --check-clock: no package a release ships has tokio's test-util among its normal
# dependencies. It runs in the full set and with --since wherever cargo's steps run, whatever changed. It asks for every
# target, offline: a machine that has not run `cargo fetch --locked` may lack another system's crates and fails it.
#
# Before any step, ci/sweep/tmpdir-check.sh looks at the directory the tests work under (TMPDIR, else /tmp): where it or a directory
# above it can be written by group or others and is not sticky (a TMPDIR made under umask 002), p-act's keygen tests would refuse
# their program, and the run stops there with one line naming the directory and its mode, exit 2. Every entry that runs the
# tests (mac-dry-run.sh, hand-test/session.sh, linux/overlay-run.sh) makes its own directory (mode 0700) under /tmp, which passes.
#
# Right after that, the run prints the size of cargo's target directory and the free space of its filesystem (`target: 11.2 GB in
# DIR; free: 132.0 GB on its filesystem, floor 30 GB`). Where the free space is under the floor, SWEEP_MIN_FREE_GB (whole
# gigabytes, default 30), the run stops there, exit 2, before any step and without deleting anything: one line STOP names the
# directory and the command that cleans it, `cargo clean --target-dir DIR`, which the person or the agent runs. A landing check
# from an empty target ends at about 10 GB, and five landings of different crates in a row at about 13 GB (measured with
# line-tables-only and no incremental compilation; 28 and 46 GB without), so a floor of 30 GB leaves the rest of the disk its
# room even for the first build.
#
# The step waits is ci/sweep/waits.py: every real-time wait in test code and test scripts is the hang guard or is named in
# ci/sweep/waits.list (doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md). It reads files only (python3, a few
# seconds). The script's head says what it cannot see.
#
# The step state is ci/sweep/state.py: where a test, run on a Mac by step 4 of ci/package/mac-dry-run.sh, can reach the
# person's own state (a place the product fixes, a program of the system, a daemon, a kill by name, a program of the
# workspace started without the options that name its state, git's configuration of the account) or copies a program of the
# system, which a Mac ends at its start (no_test_runs_a_copy_of_a_system_program) and is not named in
# ci/sweep/state.list with its reason (doc/mac-tests-and-the-persons-state.md). It reads files only. The script's head says
# what it cannot see. Whatever a test does, the sweep gives git no configuration of the account (GIT_CONFIG_GLOBAL=/dev/null,
# GIT_CONFIG_NOSYSTEM=1, below), and the step fails where that is gone.
# The step shell-settings is ci/sweep/shell-settings.py: no script of the repository writes a setting before a call of a
# shell function (`NAME=value fn args`), which stays set after the call in the sh of a Mac (bash 3.2 as sh, POSIX mode) and
# not in dash or bash 5, so that one case's switch reaches every later case there only. It reads files only (python3, a
# second). The script's head says what it cannot see. Debian's ksh93 and zsh (run as sh) keep such a setting too, which shows
# the fault in the guest (ci/hand-test/README.md).
#
# The step probe-broker (p-robe's tests/stage2_broker.rs; Linux only; with --since where p-robe is among the crates tested) runs the real
# `page`, `pledge serve` and `pact` against probe's service over TCP and TLS: an approved and a declined call, and a
# withdrawal or a blocked delegation key while a request waits. It needs p-robe's feature test-verbs, which the workspace
# test round leaves off: with it the round would not test the table a release has. It builds `pledge` and
# `pact` again for itself, which is why it runs in the target directory of its own (below). It fails where no TCP port can be bound. Elsewhere than on Linux it does not run and says
# nothing: it shows nothing of a Mac and has not run on one.
#
# The step probe-syslog (ci/sweep/probe-syslog.sh; Linux only; with --since where p-robe or p-act is among the crates tested, or ci/sweep changed) runs p-robe's
# tests, in the build a workspace round has and in the one with test-verbs, in a mount namespace in which /usr/bin/logger is a
# stand-in that counts its calls, and fails on one: no test of p-robe writes to the system log of whoever runs it. The script's
# head says which tests the namespace cannot run. Elsewhere than on Linux it says SKIPPED. It builds `prover` (p-rover) first: the
# tests that run it do not build another package's program when one is there.
#
# A step never runs a program of target/ that it has not built from this checkout first (cargo does nothing for a fresh one):
# probe-broker's tests build pledge, pact and page, mac-apps builds pledge and, off a Mac, preserve, probe-syslog builds prover, and the
# flow test that runs the real pledge (app-run-test.sh) has it built in its job. A new step or test that starts a program
# out of target/ builds it the same way.
#
# With --since, the tests and clippy of a changed crate get the features the workspace test round gives that crate, also
# those only another crate turns on: built alone it would leave out the tests behind them. The step features asks cargo
# for them (`cargo tree`; its log has one line for each crate of the workspace).
#
# The release's test part as a fresh account on an overlay root (ci/linux/overlay-run.sh) is no step of the sweep, in the full
# set or at a landing: a release candidate runs it once (`sh ci/linux/overlay-run.sh --candidate`, ci/linux/README.md, "The
# test part of the release, in the guest").
#
# The shell tests, none of them a cargo step. A changed `.md` file runs none of them.
#   ci-linux-tests       ci/linux/tests/run-tests.sh, where a file under ci/linux or ci/package changed.
#   sweep-tests          ci/sweep/tests/mac-apps-test.sh, where a file under ci/sweep changed.
#   sweep-waits-test     ci/sweep/tests/waits-test.sh, where a file under ci/sweep changed: the step waits' own script.
#   sweep-state-test     ci/sweep/tests/state-test.sh, where a file under ci/sweep changed: the step state's own script.
#   sweep-shell-settings-test  ci/sweep/tests/shell-settings-test.sh, where a file under ci/sweep changed: the step
#                        shell-settings' own script.
#   sweep-tmpdir-test    ci/sweep/tests/tmpdir-test.sh, where a file under ci/sweep changed: that a group-writable temporary directory
#                        stops the sweep before any step, naming it (ci/sweep/tmpdir-check.sh).
#   sweep-flow-signals-test  ci/sweep/tests/flow-signals-test.sh, where a file under ci/sweep changed: that the flow tests
#                        start with INT, HUP, QUIT, TERM and PIPE ignored, as under a background job.
#   sweep-space-test     ci/sweep/tests/space-test.sh, where a file under ci/sweep changed: that a disk with less free space than
#                        the floor stops the sweep before its first step, naming the command that cleans the target.
#   sweep-features-test  ci/sweep/tests/features-test.sh, where a file under ci/sweep changed: the features of a
#                        changed crate, with the real cargo on a small workspace of its own.
#   sweep-dependents-test  ci/sweep/tests/dependents-test.sh, where a file under ci/sweep changed: the crates the landing
#                        check tests for a changed crate, with the real cargo on a small workspace of its own.
#   clock-test           ci/package/tests/clock-test.sh, where a file under ci/package changed: the check the step clock
#                        runs, with the real cargo on a small workspace of its own.
#   package-scripts-tests  ci/package/tests/scripts-test.sh, on any system: the package's preinstall, postinstall and
#                        uninstall.sh against a model of the system's tools. Where a file under ci/package or
#                        crates/p-ledge/mac/package changed.
#   release-script-test  ci/package/tests/release-test.sh (release.sh, the promotion of a dry run, against a bare repository for
#                        GitHub and stand-ins for gh, sign-mac.sh and unzip) and ci/package/tests/mac-dry-run-test.sh
#                        (mac-dry-run.sh, with build-mac.sh --compile-only and --dry-run under it, against stand-ins for the
#                        build), on any system with jq and python3.
#                        Where a file under ci/package, .github/workflows/release.yml (its checks are in tests/workflow-checks.sh) or
#                        crates/p-ledge/mac/hand-test/found.sh changed. On a Mac without
#                        jq it says SKIPPED; elsewhere a missing jq fails it.
#   package-mac-tests    ci/package/tests/run-tests.sh, on a Mac only: build-mac.sh and sign-mac.sh against stand-ins for
#                        Apple's tools. Where a file under ci/package changed; elsewhere than on a Mac it says SKIPPED.
#                        It also reads files outside ci/package (p-ledge's mac/ and some sources of p-ledge and
#                        p-reserve, the lists in mac/apps/bundle): a change of those alone runs it in the full set only.
#   flow-<owner>-<name>  the flow test <name>-test.sh of a hand script, against stand-ins; <owner> is `ci` or the crate.
#                        Where a file in a hand-test directory (ci/hand-test, crates/*/mac/hand-test) changed, the tests of
#                        that directory's tests/ that reach the file (ci/sweep/flows.py: a test that names the file, or a
#                        script that names it, and so on; every test of the directory where none does, which is the case
#                        for a file nothing names); flow-ci-session also where a hand script of any of them changed.
#                        A change of ci/runner/account-trial.sh or its reading library runs flow-ci-account-trial-parse only
#                        (what the script reads from text, against sample text; the rest of that script is the operator's, on a Mac).
#                        The full set runs every flow test.
#                        They run side by side, three at a time, the three longest first, each under a TMPDIR of its
#                        own with a short name, which control-run's socket needs; their lines come once all have ended,
#                        each with its own time. They start at the head of the run, beside the cargo steps (they wait
#                        for pauses and stand-ins and need nothing a cargo step builds), and the run collects them where
#                        they stood.
#                        A test that runs beside others matches processes and files by its own directory only, never by
#                        a name another test or session could carry.
#
# The checks of mac/apps (the step mac-apps) build its targets that need no Apple framework and run front-checks against
# the `pledge` built from this checkout and, elsewhere than on a Mac, against its `preserve` built with the engine (a Mac's
# preserve takes no local target, so there front-checks says SKIPPED for those). With --since they run where one of these
# changed (a `.md` file runs nothing):
#   mac/apps/                        the apps themselves
#   crates/p-ledge/src/control.rs    control.sock: its framing, its commands, the replies for keys, programs, the record
#   crates/p-ledge/src/control_rules.rs  who may say which command there
#   crates/p-ledge/src/events.rs     what events.subscribe delivers
#   crates/p-ledge/src/record.rs     the record's entries
#   crates/p-ledge/src/agents.rs     the replies for delegations
#   crates/p-ledge/src/status.rs     the reply to status
#   crates/p-reserve/src/serve/      preserve's socket: its messages, status, events, jobs, reading, restore
#   crates/p-reserve/src/repo.rs     the records of snapshots and entries
# A change elsewhere that alters what an app is told runs them in the full set only. The text check holds the apps' own
# copy of the escape rule against fixed strings: a change of the rule in p-ermit or p-ledge does not turn it red.
#
# mac-apps and the flow tests each work in a directory under /tmp (sw.*). It is removed, and every process that names a
# file in it is ended, when the step ends and when the run is ended by HUP, INT or TERM: `pledge serve` is in a process
# group of its own, which a signal to the run does not reach, and it does not end with the checks that started it.
# SIGKILL cannot be caught: after one, both stay. What SwiftPM writes under TMPDIR goes into that
# directory too, on a Mac as well, and with SWEEP_SWIFT its configuration goes under cargo's target directory. ci/sweep/tests/mac-apps-test.sh holds this for
# mac-apps against a stand-in compiler: in the full set, and with --since where ci/sweep changed.
#
# The step needs a Swift compiler, 5.9 or later. On a Mac it is the `swift` on the PATH. Elsewhere the run is given the
# directory a copy was unpacked into, in SWEEP_SWIFT (an absolute path), and without it the step says SKIPPED. The copy is
# Debian's own (trixie), checked by apt against the signed index and never installed; nothing of it goes into a build or
# a commit. In a new, empty directory outside the checkout, which needs about 3 GB:
#   apt-get download swiftlang libswiftlang libncurses6 libpython3.13
#   for f in ./*.deb; do dpkg-deb -x "$f" root; done
# and then SWEEP_SWIFT="$PWD/root" for the sweep. The host's own gcc, binutils and the other libraries those packages
# depend on are used as installed. The build's output and the compiler's caches go to swift/ under cargo's target
# directory.
#
# The p-reserve engine tests (the step reserve-engine) need `restic` on the PATH, and their SFTP tests an `sshd` at
# /usr/sbin/sshd or /usr/bin/sshd (the PATH is not searched for it), `ssh`, `ssh-keygen`, `ssh-agent` and a local TCP
# port. A missing `restic` fails the step on Linux, and on a Mac, where none is installed with the system, the step says
# SKIPPED; a missing `sshd` fails it on Linux, and the step's log says why. On a Mac the
# SFTP tests that cannot start an `sshd` say SKIPPED and pass. p-ledge's login test, in the step test, needs the same
# `sshd`, `ssh`, `ssh-keygen`, a local TCP port and $USER: on Linux it fails without an `sshd`; on a Mac it is not run and says SKIPPED (an `sshd` there would run as the person).
#
# The workspace round, the p-reserve engine tests and every `cargo test` of --since run on Linux through ci/sweep/par-test.py:
# cargo builds the test binaries once, with the arguments it is given (so the features are unified as before), and the
# binaries then run half as many at a time as there are cpus, each started as cargo starts it (its package's directory,
# CARGO_MANIFEST_DIR, CARGO_BIN_EXE_*); the doc tests follow. A test binary must not rely on running alone: one that does
# is red here and is repaired as that. On a Mac cargo runs them, one after the other, as before. The binaries start the
# slowest first, by the time each took when it last ran (sweep-times.json in target/debug: not in the repository, and the
# run says its five slowest); a binary that is new starts by its size.
# On Linux the steps that build with other features than the workspace round (reserve-engine, mac-apps, probe-broker,
# probe-syslog) write the same files in target/debug as the cargo steps, so they run one after the other in a job of their
# own that starts at the head of the run, with the target directory target/variants (about 5 GB; the first run of a checkout
# builds it cold, about 150 s). Their lines are printed at the end of the run. A Mac runs them in its one target directory
# where they have always stood.
# The tests run once, under umask 022. ci/linux runs them under 022 (with --full also 002 and 077), and runs the p-act guard
# (serde_json's preserve_order for the whole build, with pact-tls and toml), which no build here can share.
cd "$(dirname "$0")/../.." || exit 2
started=$(date +%s)
# Nothing of the account's git reaches a test: no global or system configuration (hooks, templates, signing, a name), so
# that a repository a test makes asks nobody and runs nobody's script. A test that needs a name sets it itself.
GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL GIT_CONFIG_NOSYSTEM
# No incremental compilation: a run builds each tree state once, so the incremental cache is written and never read, and a
# target kept across landings grows by it (about 0.8 GB for each rebuild of a crate, measured). It costs a rebuild after a
# small change about 9 s more.
CARGO_INCREMENTAL=0
export CARGO_INCREMENTAL
# In the order they run: the quick ones that others need or that fail early first.
test_steps="holder-tests test reserve-engine mac-apps package-mac-tests release-script-test package-scripts-tests clock-test
ci-linux-tests sweep-tests flow-tests"
usage() { echo "usage: sh ci/sweep/sweep.sh [--since <commit> | --test-steps | --step <name>]"; exit 2; }
since= step= show_output=
case "$1" in
  '') ;;
  --since) since=$2; [ -n "$since" ] || usage ;;
  --test-steps) printf '%s\n' $test_steps; exit 0 ;;
  --step)
    step=$2
    printf '%s\n' $test_steps | grep -qxF -- "$step" || usage ;;
  *) usage ;;
esac
# What the tests work under must be a directory p-act's keygen tests accept (ci/sweep/tmpdir-check.sh): else stop here, naming it.
sh ci/sweep/tmpdir-check.sh "${TMPDIR:-/tmp}" || exit 2
# The size of cargo's target directory and the free space of its filesystem, once at the start (the step that keeps a run from
# filling the disk). Where less is free than the floor (SWEEP_MIN_FREE_GB, whole gigabytes) the run stops here, before it builds
# anything, with one line that names the directory and the command to clean it. This script deletes nothing there itself.
# The directory is CARGO_TARGET_DIR, else target/ of this checkout (no build.target-dir is set in .cargo/config.toml); where
# it does not exist yet the filesystem of its nearest existing parent is read.
target_dir=${CARGO_TARGET_DIR:-target}
case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
disk_dir=$target_dir
while [ ! -d "$disk_dir" ] && [ "$disk_dir" != / ]; do disk_dir=${disk_dir%/*}; [ -n "$disk_dir" ] || disk_dir=/; done
target_kb=0
[ ! -d "$target_dir" ] || target_kb=$(du -sk "$target_dir" 2> /dev/null | awk '{ print $1 + 0 }')
free_kb=$(df -Pk "$disk_dir" 2> /dev/null | awk 'NR == 2 { print $4 + 0 }')
min_free_gb=${SWEEP_MIN_FREE_GB:-30}
gb() { awk -v k="$1" 'BEGIN { printf "%.1f", k / 1048576 }'; }
if [ -z "$free_kb" ]; then
  echo "STOP: the free space of the filesystem of $target_dir cannot be read (df): nothing is built"
  exit 2
fi
echo "target: $(gb "$target_kb") GB in $target_dir; free: $(gb "$free_kb") GB on its filesystem, floor $min_free_gb GB (SWEEP_MIN_FREE_GB)"
if [ "$free_kb" -lt $((min_free_gb * 1048576)) ]; then
  echo "STOP: $(gb "$free_kb") GB are free on the filesystem of $target_dir, under the floor of $min_free_gb GB, and the target holds $(gb "$target_kb") GB: nothing is built. Free the space, for this target with: cargo clean --target-dir $target_dir"
  exit 2
fi
# What an earlier run of this checkout that was ended by SIGKILL left, by the paths it wrote at its start and only where a
# path has the name of a directory this script makes.
sweep_run=$(git rev-parse --git-path sweep-run 2> /dev/null)
if [ -n "$sweep_run" ] && [ -f "$sweep_run" ]; then
  while IFS= read -r old; do
    case "$old" in
      /*/sweep.??????|/*/sweep-tmp.??????|/*/sw.??????) [ ! -d "$old" ] || rm -rf "${old:?}" ;;
    esac
  done < "$sweep_run"
  rm -f "$sweep_run"
fi
[ -z "$sweep_run" ] || : > "$sweep_run"
made_out=
if [ -n "$TMPDIR" ]; then
  out="$TMPDIR/sweep"
  mkdir -p "$out" || exit 2
else
  out=$(mktemp -d /tmp/sweep.XXXXXX) || exit 2
  made_out=1
  echo "logs: $out"
  [ -z "$sweep_run" ] || echo "$out" >> "$sweep_run"
fi
# The temporary directory of the run: empty now, and empty again at the end of a run that leaves nothing.
priv=$(mktemp -d "${TMPDIR:-/tmp}/sweep-tmp.XXXXXX") || exit 2
[ -z "$sweep_run" ] || echo "$priv" >> "$sweep_run"
TMPDIR=$priv
export TMPDIR
# What a run makes outside its logs, cargo's target directory and `priv`: `short`, a step's directory under /tmp, and the
# processes that name a file in it.
short=
leave_nothing() {
  [ -n "$short" ] || return 0
  if pkill -f -- "$short/"; then
    tries=0
    while pgrep -f -- "$short/" > /dev/null && [ "$tries" -lt 50 ]; do sleep 0.1; tries=$((tries + 1)); done
    pkill -KILL -f -- "$short/"
  fi
  rm -rf "${short:?}"
  short=
}
# The same for the flow tests, which run beside the cargo steps (flow_start): their directory under /tmp, and the background
# job that runs them, ended with everything it started where the run is ended before flow_collect has waited for it.
flow_short= flow_pid=
kill_tree() {
  for child in $(pgrep -P "$1" 2> /dev/null); do kill_tree "$child"; done
  kill "$1" 2> /dev/null
}
flow_leave() {
  [ -z "$flow_pid" ] || kill_tree "$flow_pid"
  flow_pid=
  [ -n "$flow_short" ] || return 0
  if pkill -f -- "$flow_short/"; then
    tries=0
    while pgrep -f -- "$flow_short/" > /dev/null && [ "$tries" -lt 50 ]; do sleep 0.1; tries=$((tries + 1)); done
    pkill -KILL -f -- "$flow_short/"
  fi
  rm -rf "${flow_short:?}"
  flow_short=
}
# At the end of the script, by whatever way: the step's directory and the run's temporary directory go, and with a green end
# the logs the run made for itself and its mark.
finish_run() {
  status=$?
  [ -z "$variants_pid" ] || kill_tree "$variants_pid"
  flow_leave
  leave_nothing
  rm -rf "${priv:?}"
  if [ "$status" -eq 0 ]; then
    [ -z "$made_out" ] || rm -rf "${out:?}"
    [ -z "$sweep_run" ] || rm -f "$sweep_run"
  fi
}
trap finish_run EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

git log --oneline -1
date
failed=0

# run NAME PATTERN COMMAND...: runs COMMAND into $out/NAME.log, prints `NAME exit N` and the log lines matching PATTERN.
run() {
  name=$1 pattern=$2
  shift 2
  t0=$(date +%s)
  "$@" > "$out/$name.log" 2>&1 < /dev/null
  rc=$?
  echo "$name exit $rc"
  echo "  $name took $(( $(date +%s) - t0 )) s, load $(cut -d' ' -f1 /proc/loadavg 2> /dev/null || uptime | sed 's/.*averages*: //; s/[, ].*//')"
  [ "$rc" -eq 0 ] || failed=1
  grep -E "$pattern" "$out/$name.log" | sort | uniq -c | sort -rn | head -20
}
tests='FAILED|^error|panicked at'
lints='^(error|warning)'

# Crates with code that only a Linux target compiles (cfg target_os = "linux"). p-act, p-age and p-robe have such code
# too but need ring, a C build script, which needs a C cross compiler: ci/linux checks them.
linux_only="p-ermit p-lumber p-roc p-usher"
# Sets of ci/clippy-sets.txt that the sweep leaves to ci/linux --full (its step clippy-sets lints them all; a run without
# --full does not). Each compiles no code that the
# workspace run or a set the sweep keeps does not compile too; its own findings are lints of an item it leaves unused,
# or a compile error in the configuration of a release binary, which ci/package/package.sh builds. The sweep keeps the
# sets with a feature off in the workspace run or a not(feature) branch: pact-tls, toml, not(service-broker),
# not(email), engine-rustic. guard-preserve-order adds one test, which ci/linux runs.
skip_sets="p-act|
p-act|--features guard-preserve-order
p-act|--no-default-features
p-act|--no-default-features --features https-client
p-act|--features service
p-act|--features service-http
p-act|--features broker-tls
p-act|--features service-broker
p-act|--features pact
p-act|--features pact-tls
p-act|--features toml
p-act|--features service-http,service-broker,pact-tls,toml
p-act|--features https-client
p-act|--features broker-test-support
p-ermit|
p-ermit|--features toml
p-ermit|--features json
p-ermit|--features test-support
p-ermit|--features toml,json,test-support
p-layer|--features service
p-layer|--features service-tests
p-reserve-core|--features engine-rustic
p-reserve|--features engine-rustic"

# Left out: PACT_REQUIRE_TCP, P_ERMIT_REQUIRE_PTY (no TCP bind or pty in a Mac sandbox),
# PUSHER_TESTS_STRICT (Linux only, needs CAP_SYS_NICE). P_ERMIT_REQUIRE_PYTHON is set on Linux only: the Mac's own
# python3 may be older than 3.12. PORTER_TESTS_STRICT too: p-orter's check needs gc, bd and dolt, and reads /proc.
# PRESERVE_REQUIRE_SSHD and PLEDGE_REQUIRE_SSHD are set on Linux only (no TCP bind or sshd in a Mac sandbox): with them,
# p-reserve's and p-reserve-core's SFTP tests and p-ledge's login test fail where they would say SKIPPED.
strict="PLAYER_TESTS_STRICT=1 PLACE_TESTS_STRICT=1 PRESERVE_TESTS_STRICT=1"
[ "$(uname -s)" != Linux ] || strict="$strict P_ERMIT_REQUIRE_PYTHON=1 PORTER_TESTS_STRICT=1 PRESERVE_REQUIRE_SSHD=1 PLEDGE_REQUIRE_SSHD=1"
umask 022

# What runs `cargo test`: on Linux ci/sweep/par-test.py, which builds once as cargo does and runs the test binaries side by
# side, half as many at a time as there are cpus (the time of a binary is mostly waiting); on a Mac cargo itself, one
# binary after the other, as the person's run of the steps has always had it.
cargo_test="cargo test"
if [ "$(uname -s)" = Linux ]; then
  test_jobs=$(( $(nproc 2> /dev/null || echo 4) / 2 ))
  [ "$test_jobs" -ge 2 ] || test_jobs=2
  cargo_test="python3 ci/sweep/par-test.py $test_jobs"
fi

# p-layer's service and its tests are behind a feature that only adds code: it joins the workspace test round.
round_features=p-layer/service-tests
# p-reserve's engine-rustic turns tests off (tests/noengine.rs), so its engine tests are a step of their own; they need
# `restic` on the PATH. APFS cannot hold file names that are not UTF-8: on a Mac those tests are left out.
reserve_skip=
[ "$(uname -s)" = Darwin ] && reserve_skip="--skip names_that_are_not_utf8"
reserve_engine() {
  env $strict $cargo_test -p p-reserve-core -p p-reserve --offline --no-fail-fast \
    --features p-reserve-core/testing,p-reserve/engine-tests -- $reserve_skip $show_output
}
reserve_step() {
  if [ "$(uname -s)" = Darwin ] && ! command -v restic > /dev/null 2>&1; then
    echo "reserve-engine SKIPPED: restic is not on the PATH"
  else
    run reserve-engine "$tests" reserve_engine
  fi
}

# clippy_sets [CRATES]: the sets of ci/clippy-sets.txt but those in skip_sets; of the named crates only, if any are named.
clippy_sets() {
  : > "$out/clippy-sets.log"
  rc=0
  if [ ! -f ci/clippy-sets.txt ]; then
    rc=1
    echo "clippy-sets: ci/clippy-sets.txt is missing"
  else
    while IFS='|' read -r c f; do
      case "$c" in ''|'#'*) continue ;; esac
      [ $# -eq 0 ] || case " $* " in *" $c "*) ;; *) continue ;; esac
      printf '%s\n' "$skip_sets" | grep -qxF "$c|$f" && continue
      echo "== $c [$f]"
      cargo clippy -p "$c" --offline --all-targets $f -- -D warnings < /dev/null 2>&1 || echo "clippy set failed: $c [$f]"
    done < ci/clippy-sets.txt >> "$out/clippy-sets.log"
  fi
  grep '^clippy set failed' "$out/clippy-sets.log" && rc=1
  echo "clippy-sets exit $rc"
  [ "$rc" -eq 0 ] || failed=1
  grep -E "$lints" "$out/clippy-sets.log" | sort | uniq -c | sort -rn | head -20
}

# linux_check CRATES: clippy (which type-checks) for aarch64 Linux, in one cargo call. On Linux the native build covers it.
linux_check() {
  [ $# -gt 0 ] || return 0
  target=aarch64-unknown-linux-gnu
  if [ "$(uname -s)" = Linux ]; then
    return 0
  elif ! command -v rustup > /dev/null 2>&1; then
    echo "linux-check SKIPPED: rustup is not on the PATH, so the installed targets are unknown"
  elif ! rustup target list --installed 2>/dev/null | grep -qx "$target"; then
    echo "linux-check SKIPPED: the target $target is not installed (rustup target add $target)"
  else
    p=
    for c in "$@"; do p="$p -p $c"; done
    # p-usher's default `email` pulls ring; the other crates have no default features.
    run linux-check "$lints" cargo clippy $p --offline --all-targets --target "$target" --no-default-features -- -D warnings
  fi
}

# mac_check: the step the_workspace_compiles_for_a_mac (ci/sweep/mac-check.sh): what step 3 of ci/package/mac-dry-run.sh compiles
# on a Mac, type-checked for aarch64-apple-darwin, so that a Linux-only item without its gate is red here and not on the
# operator's Mac. On a Mac the build is that check and the step does not exist. About 55 s cold and 15 s warm (measured).
mac_check() {
  [ "$(uname -s)" != Darwin ] || return 0
  run the_workspace_compiles_for_a_mac '^(error|the_workspace_compiles_for_a_mac)' sh ci/sweep/mac-check.sh
}

# apps_checks [pledge]: front-checks of mac/apps against the programs of this checkout; with `pledge`, pledge is built
# first (a run with a workspace build has it already). preserve is built here, with the engine, which that build lacks.
apps_checks() {
  if [ -n "$SWEEP_SWIFT" ]; then
    swift="$SWEEP_SWIFT/usr/libexec/swift/bin/swift"
    if [ ! -x "$swift" ]; then
      echo "mac-apps exit 2: SWEEP_SWIFT is set and $swift is not there"
      failed=1
      return
    fi
  elif [ "$(uname -s)" = Darwin ] && command -v swift > /dev/null 2>&1; then
    swift=swift
  else
    echo "mac-apps SKIPPED: no Swift compiler is given (SWEEP_SWIFT; this script's head says how the copy is made)"
    return 0
  fi
  short=$(mktemp -d /tmp/sw.XXXXXX) || { echo "mac-apps exit 2: no directory under /tmp"; failed=1; return; }
  [ -z "$sweep_run" ] || echo "$short" >> "$sweep_run"
  run mac-apps '^FAIL|error:|^SKIPPED|checks, [0-9]+ failures|^ +[a-z_]+: ' apps_run "$@"
  leave_nothing
}
apps_run() {
  target_dir=${CARGO_TARGET_DIR:-target}
  case "$target_dir" in /*) ;; *) target_dir="$PWD/$target_dir" ;; esac
  [ "$1" != pledge ] || cargo build -p p-ledge --bin pledge --offline || return
  [ "$(uname -s)" = Darwin ] || cargo build -p p-reserve --features engine-rustic --bin preserve --offline || return
  (
    # What SwiftPM makes in TMPDIR (TemporaryDirectory.*, the locks of its caches and manifests) goes into the step's own
    # directory, on a Mac as elsewhere, so that the run's temporary directory holds only what a test or a script of ours made.
    export TMPDIR="$short"
    # An unpacked copy has libraries of its own, and writes nothing into the person's home or beside the step's directory
    # under /tmp. SwiftPM takes its configuration directory from the account, not from HOME: XDG_CONFIG_HOME names it.
    if [ -n "$SWEEP_SWIFT" ]; then
      export LD_LIBRARY_PATH="$SWEEP_SWIFT/usr/lib/$(uname -m)-linux-gnu" HOME="$target_dir/swift/home"
      export XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/.cache"
      mkdir -p "$HOME" || exit
    fi
    "$swift" build --package-path mac/apps --scratch-path "$target_dir/swift" --product front-checks &&
      "$target_dir/swift/debug/front-checks" --pledge "$target_dir/debug/pledge" \
        --preserve "$target_dir/debug/preserve"
  )
}

probe_syslog() { run probe-syslog '^probe-syslog' sh ci/sweep/probe-syslog.sh; }

probe_broker() {
  [ "$(uname -s)" = Linux ] || return 0
  run probe-broker "$tests" env $strict PACT_REQUIRE_TCP=1 cargo test -p p-robe --offline --no-fail-fast \
    --features test-verbs --test stage2_broker
}

ci_linux_tests() { run ci-linux-tests '^(FAIL|STOP)' sh ci/linux/tests/run-tests.sh; }
sweep_tests() {
  run sweep-tests '^(FAIL|STOP)' sh ci/sweep/tests/mac-apps-test.sh
  run sweep-features-test '^(FAIL|STOP)' sh ci/sweep/tests/features-test.sh
  run sweep-dependents-test '^(FAIL|STOP)' sh ci/sweep/tests/dependents-test.sh
  run sweep-waits-test '^(FAIL|STOP)' sh ci/sweep/tests/waits-test.sh
  run sweep-state-test '^(FAIL|STOP)' sh ci/sweep/tests/state-test.sh
  run sweep-shell-settings-test '^(FAIL|STOP)' sh ci/sweep/tests/shell-settings-test.sh
  run sweep-flow-signals-test '^(FAIL|STOP)' sh ci/sweep/tests/flow-signals-test.sh
  run sweep-tmpdir-test '^(FAIL|STOP)' sh ci/sweep/tests/tmpdir-test.sh
  run sweep-space-test '^(FAIL|STOP)' sh ci/sweep/tests/space-test.sh
}
clock_test() { run clock-test '^(FAIL|STOP)' sh ci/package/tests/clock-test.sh; }
package_scripts_tests() { run package-scripts-tests '^(FAIL|STOP)' sh ci/package/tests/scripts-test.sh; }
release_script_test() {
  if [ "$(uname -s)" = Darwin ] && ! command -v jq > /dev/null 2>&1; then
    echo "release-script-test SKIPPED: jq is not on the PATH"
    return 0
  fi
  run release-script-test '^(FAIL|STOP)' sh -c \
    'sh ci/package/tests/release-test.sh; r=$?; sh ci/package/tests/mac-dry-run-test.sh || r=1; exit $r'
}
# The script stops off a Mac. It is not run over stand-ins for the Mac's own tools: such a run is no check.
package_mac_tests() {
  system=$(uname -s)
  if [ "$system" != Darwin ]; then
    echo "package-mac-tests SKIPPED: ci/package/tests/run-tests.sh runs on a Mac only, and this system is $system"
    return 0
  fi
  run package-mac-tests '^(FAIL|STOP)' sh ci/package/tests/run-tests.sh
}

holder_tests() {
  system=$(uname -s)
  if [ "$system" != Darwin ]; then
    echo "holder-tests SKIPPED: make test of p-ledge/mac needs a Mac's frameworks, and this system is $system"
    return 0
  fi
  run holder-tests '^FAIL|error:|tests, [0-9]+ failures' make -C crates/p-ledge/mac test
}
# The workspace test round of --step test (this script's head).
step_round() {
  swift_required=
  if [ "$(uname -s)" = Darwin ]; then
    run holder-fakes 'error:' make -C crates/p-ledge/mac fake dialog-scripted
    swift_required=PLEDGE_REQUIRE_SWIFT_HOLDER=1
  fi
  run test "$tests" env $strict $swift_required $cargo_test --workspace --offline --locked --no-fail-fast \
    --features "$round_features" -- --show-output
}

# flow_name TEST: the step's name, flow-<owner>-<name>.
flow_name() {
  case "$1" in crates/*) owner=${1#crates/}; owner=${owner%%/*} ;; *) owner=ci ;; esac
  n=${1##*/}
  echo "flow-$owner-${n%-test.sh}"
}

# flow_start TEST...: starts the flow tests named in the background, flow_jobs of them at a time, and returns; flow_collect
# waits for them and prints one step for each. A flow test runs a script against stand-ins and spends its time in pauses and
# in waiting for a stand-in, not in the cpus, and needs nothing that a cargo step builds: it starts at the head of the run
# and ends beside the cargo steps, which would otherwise wait for it at the end (ci/hand-test/README.md has their times).
flow_jobs=3
flow_names=
flow_start() {
  flow_names=
  [ $# -gt 0 ] || return 0
  flow_short=$(mktemp -d /tmp/sw.XXXXXX) || { echo "flow-tests exit 2: no directory under /tmp"; failed=1; return; }
  [ -z "$sweep_run" ] || echo "$flow_short" >> "$sweep_run"
  flow_names=$*
  # app-run-test.sh runs the real pledge of target/debug, which nothing else would have built from this checkout when the
  # test starts (it starts at the head of the run, beside the workspace build): its job builds pledge first, as the step
  # mac-apps does (cargo waits for the build directory while the workspace build holds it, and does nothing when pledge is fresh).
  # The three longest start first, so that none of them is left to run alone at the end.
  first= rest=
  for t in "$@"; do
    rm -f "$out/$(flow_name "$t").rc"
    case "$t" in */session-test.sh|*/setup-run-test.sh|*/run-test.sh) first="$first $t" ;; *) rest="$rest $t" ;; esac
  done
  # xargs starts the tests, not a `&` for each: a shell starts a background command with SIGINT and SIGQUIT ignored, which a
  # script under test cannot undo, and a Ctrl-C would not end it. Each test starts with INT, HUP, QUIT, TERM and PIPE
  # ignored all the same (the first three are what a background job or nohup hands on; the whole job here is one): every
  # flow test begins with signals_default (ci/hand-test/tests/time-limit.sh), which sets them to their default, and is
  # green either way; one that has not is red where it signals what it starts
  # (a_flow_test_gives_the_same_result_with_signals_ignored_at_its_start, held by ci/sweep/tests/flow-signals-test.sh).
  {
    i=0
    for t in $first $rest; do
      i=$((i + 1))
      echo "$i $(flow_name "$t") $t"
    done | xargs -n 3 -P "$flow_jobs" sh -c '
      mkdir "$1/$3" || exit
      trap "" INT HUP QUIT TERM PIPE
      case "$5" in */app-run-test.sh)
        cargo build -p p-ledge --bin pledge --offline > "$2/$4.log" 2>&1 < /dev/null || { echo "1 0" > "$2/$4.rc"; exit 0; } ;;
      esac
      started=$(date +%s)
      TMPDIR=$1/$3 sh "$5" > "$2/$4.log" 2>&1 < /dev/null
      echo "$? $(( $(date +%s) - started ))" > "$2/$4.rc"' sh "$flow_short" "$out"
  } &
  flow_pid=$!
}
flow_collect() {
  [ -z "$flow_pid" ] || wait "$flow_pid"
  flow_pid=
  for t in $flow_names; do
    name=$(flow_name "$t")
    rc= secs=
    { read -r rc secs < "$out/$name.rc"; } 2> /dev/null
    echo "$name exit ${rc:-2}"
    [ -z "$secs" ] || echo "  $name took $secs s, load $(cut -d' ' -f1 /proc/loadavg 2> /dev/null || uptime | sed 's/.*averages*: //; s/[, ].*//')"
    if [ "$rc" != 0 ]; then
      failed=1
      echo "  log: $out/$name.log"
    fi
    grep -E '^(FAIL|STOP)' "$out/$name.log" 2> /dev/null | sort | uniq -c | sort -rn | head -20
  done
  flow_names=
  flow_leave
}
flow_tests() { flow_start "$@"; flow_collect; }

# The steps that build with other features than the workspace round (reserve-engine, mac-apps, probe-broker, probe-syslog) write
# the same files in target/debug as the cargo steps do (target/debug/preserve, pledge, pact), so they cannot run beside them
# there. On Linux they run one after the other in a background job of their own with a target directory of their own,
# $target_dir/variants (about 5 GB; the first run of a checkout builds it cold, 150 s, later ones rebuild what changed), and
# their lines are printed where the run ends (variants_collect). A Mac, where the person's run has always been one step after
# the other in one target directory, runs each at its old place (variant_inline).
# v_reserve, v_apps, v_broker and v_syslog say which of them the run is due to make.
v_reserve= v_apps= v_broker= v_syslog= variants_pid=
variant_steps() {
  [ -z "$v_reserve" ] || reserve_step
  [ -z "$v_apps" ] || apps_checks pledge
  [ -z "$v_broker" ] || probe_broker
  [ -z "$v_syslog" ] || probe_syslog
}
variants_start() {
  [ "$(uname -s)" = Linux ] || return 0
  [ -n "$v_reserve$v_apps$v_broker$v_syslog" ] || return 0
  rm -f "$out/variants.out" "$out/variants.failed"
  (
    trap 'leave_nothing; exit 143' TERM HUP
    CARGO_TARGET_DIR=$target_dir/variants
    export CARGO_TARGET_DIR
    variant_steps
    echo "$failed" > "$out/variants.failed"
  ) > "$out/variants.out" 2>&1 < /dev/null &
  variants_pid=$!
}
variants_collect() {
  [ -n "$variants_pid" ] || return 0
  wait "$variants_pid"
  variants_pid=
  cat "$out/variants.out"
  [ "$(cat "$out/variants.failed" 2> /dev/null || echo 1)" = 0 ] || failed=1
}
# variant_inline STEP: the step here, on a system that does not run them in the background.
variant_inline() { [ "$(uname -s)" = Linux ] || "$@"; }

# crate_features CRATE...: the named crates' features in the workspace test round, as cargo's `--features` takes them
# (`crate/feature,...`), from the log of the step features.
crate_features() {
  awk -F'|' -v crates="$*" '
    BEGIN { n = split(crates, c, " "); for (i = 1; i <= n; i++) named[c[i]] = 1 }
    { split($1, package, " "); name = package[1] }
    NF > 1 && named[name] {
      sub(/ \(\*\)$/, "", $2)
      m = split($2, f, ",")
      for (i = 1; i <= m; i++) { list = list comma name "/" f[i]; comma = "," }
    }
    END { print list }' "$out/features.log"
}

# The whole workspace, in both forms. The formatter is the one of the cargo that builds and tests here.
format_check() { run fmt '^Diff in' cargo fmt --all --check; }
waits_check() { run waits '^(FAIL|red|green)' python3 ci/sweep/waits.py; }
state_check() { run state '^(FAIL|red|green)' python3 ci/sweep/state.py; }
shell_settings_check() { run shell-settings '^(FAIL|green)' python3 ci/sweep/shell-settings.py; }
clock_check() { run clock '^(FAIL|STOP|error)' sh ci/package/package.sh --check-clock --offline; }

if [ -n "$step" ]; then
  show_output=--show-output
  case "$step" in
    holder-tests) holder_tests ;;
    test) step_round ;;
    reserve-engine) reserve_step ;;
    mac-apps) apps_checks pledge ;;
    package-mac-tests) package_mac_tests ;;
    release-script-test) release_script_test ;;
    package-scripts-tests) package_scripts_tests ;;
    clock-test) clock_test ;;
    ci-linux-tests) ci_linux_tests ;;
    sweep-tests) sweep_tests ;;
    flow-tests) flow_tests ci/hand-test/tests/*-test.sh crates/*/mac/hand-test/tests/*-test.sh ;;
  esac
elif [ -z "$since" ]; then
  format_check
  waits_check
  state_check
  shell_settings_check
  flow_start ci/hand-test/tests/*-test.sh crates/*/mac/hand-test/tests/*-test.sh
  v_reserve=1 v_apps=1 v_broker=1 v_syslog=1
  variants_start
  run build '^error' cargo build --workspace --offline --all-targets --features "$round_features"
  clock_check
  run test "$tests" env $strict $cargo_test --workspace --offline --no-fail-fast --features "$round_features"
  variant_inline reserve_step
  variant_inline apps_checks
  run clippy "$lints" cargo clippy --workspace --offline --all-targets --features "$round_features" -- -D warnings
  clippy_sets
  linux_check $linux_only
  mac_check
  ci_linux_tests
  sweep_tests
  clock_test
  package_scripts_tests
  release_script_test
  package_mac_tests
  flow_collect
  variant_inline probe_broker
  variant_inline probe_syslog
  variants_collect
else
  git rev-parse --verify --quiet "$since^{commit}" > /dev/null || { echo "--since: $since is not a commit"; exit 2; }
  changed=
  docs=
  infra=
  linux_ci=
  sweep_ci=
  hand_files=
  hand_script=
  apps=
  pkg_scripts=
  pkg_release=
  pkg_mac=
  pkg_clock=
  whole=
  lock=
  built_from=
  sets_all=
  docs_lint=
  # --no-renames: a file moved away counts where it was, too.
  for f in $(git diff --name-only --no-renames "$since"); do
    case "$f" in
      *.md) ;;
      ci/linux/*|ci/package/*) linux_ci=1 ;;
      ci/sweep/*) sweep_ci=1 ;;
      ci/runner/account-trial*.sh) hand_files="$hand_files ci/hand-test/tests/account-trial-parse-test.sh" ;;
      ci/hand-test/*|crates/*/mac/hand-test/*)
        hand_files="$hand_files $f"
        case "$f" in */hand-test/tests/*) ;; *) hand_script=1 ;; esac ;;
    esac
    case "$f" in
      *.md) ;;
      mac/apps/*) apps=1 ;;
      crates/p-ledge/src/control.rs|crates/p-ledge/src/control_rules.rs|crates/p-ledge/src/events.rs) apps=1 ;;
      crates/p-ledge/src/record.rs|crates/p-ledge/src/agents.rs|crates/p-ledge/src/status.rs) apps=1 ;;
      crates/p-reserve/src/serve/*|crates/p-reserve/src/repo.rs) apps=1 ;;
    esac
    case "$f" in
      *.md) ;;
      Cargo.toml) whole=1 ;;
      Cargo.lock) lock=1 ;;
      ci/built_from.rs) built_from=1 ;;
      ci/clippy-sets.txt) sets_all=1 ;;
      ci/docslint_procession.py) docs_lint=1 ;;
      ci/*/*) ;;
      ci/*) whole=1 ;;
    esac
    case "$f" in
      *.md) ;;
      ci/package/*) pkg_scripts=1; pkg_release=1; pkg_mac=1; pkg_clock=1 ;;
      crates/p-ledge/mac/package/*) pkg_scripts=1 ;;
      crates/p-ledge/mac/hand-test/found.sh|.github/workflows/release.yml) pkg_release=1 ;;
    esac
    case "$f" in
      *.md) docs="$docs $f" ;;
      crates/*/*) c=${f#crates/}; c=${c%%/*}
        case " $changed " in *" $c "*) ;; *) changed="$changed $c" ;; esac ;;
      ci/*|.cargo/*|Cargo.toml|Cargo.lock|rustfmt.toml) infra="$infra $f" ;;
      *) docs="$docs $f" ;;
    esac
  done
  # The crates whose build.rs includes ci/built_from.rs changed with it.
  if [ -n "$built_from" ]; then
    for b in $(grep -l 'ci/built_from\.rs' crates/*/build.rs); do
      c=${b#crates/}; c=${c%%/*}
      case " $changed " in *" $c "*) ;; *) changed="$changed $c" ;; esac
    done
  fi
  echo "changed crates:${changed:- none}"
  waits_check
  state_check
  shell_settings_check
  [ -z "$docs" ] || echo "docs and other files:$docs"
  [ -z "$infra" ] || echo "workspace files:$infra; the full set is not run here: a workspace build, the tests of the changed crates and of what depends on them (every crate for Cargo.toml, those the lock resolves differently for Cargo.lock) and the shell tests of the changed paths only"
  if [ -z "$changed" ] && [ -z "$infra" ]; then
    if [ -n "$docs" ]; then run docslint '' docslint check; else echo "nothing changed since $since"; fi
    [ -z "$apps" ] || apps_checks pledge
  else
    # The flow tests of what changed start now and are collected where they stood: they wait for pauses and stand-ins.
    flows=
    [ -z "$hand_files" ] || flows=$(python3 ci/sweep/flows.py $hand_files) || { echo "flows exit $?"; failed=1; flows=; }
    flows=$(printf '%s\n' "$flows" | tr '\n' ' ')
    session=ci/hand-test/tests/session-test.sh
    [ -z "$hand_script" ] || case " $flows " in *" $session "*) ;; *) flows="$flows $session" ;; esac
    flow_start $flows
    format_check
    # The crates whose tests run: the changed ones and what depends on them; with a change of the workspace, every crate.
    tested=
    lock_crates=
    if [ -n "$lock" ] && [ -z "$whole" ]; then
      if lock_crates=$(python3 ci/sweep/dependents.py --lock-since "$since" 2> /dev/null); then
        [ -z "$lock_crates" ] || echo "crates that Cargo.lock now resolves differently: $lock_crates"
      else
        echo "Cargo.lock: what it resolved at $since cannot be compared, so every crate is tested"
        whole=1
      fi
    fi
    if [ -n "$whole" ]; then
      dep_args=--all
    else
      dep_args=$(echo $changed $lock_crates)
    fi
    if [ -n "$dep_args" ]; then
      if tested=$(python3 ci/sweep/dependents.py $dep_args 2> "$out/dependents.log"); then
        echo "tests of: $tested"
      else
        echo "dependents exit $?"
        cat "$out/dependents.log"
        failed=1
        tested=$changed
      fi
    fi
    syslog_due=
    case " $tested " in *" p-robe "*|*" p-act "*) syslog_due=1 ;; esac
    [ -z "$sweep_ci" ] || syslog_due=1
    case " $tested " in *" p-reserve-core "*|*" p-reserve "*) v_reserve=1 ;; esac
    v_apps=$apps v_syslog=$syslog_due
    case " $tested " in *" p-robe "*) v_broker=1 ;; esac
    variants_start
    run build '^error' cargo build --workspace --offline --all-targets --features "$round_features"
    clock_check
    if [ -n "$tested$changed" ]; then
      run features '^error' cargo tree --workspace --offline --depth 0 --prefix none --format '{p}|{f}' \
        --features "$round_features"
    fi
    if [ -n "$tested" ]; then
      if [ -n "$whole" ]; then
        run test "$tests" env $strict $cargo_test --workspace --offline --no-fail-fast --features "$round_features"
      else
        pt=
        for c in $tested; do pt="$pt -p $c"; done
        feats=$(crate_features $tested)
        [ -z "$feats" ] || { echo "features of the crates tested: $feats"; feats="--features $feats"; }
        run test "$tests" env $strict $cargo_test $pt --offline --no-fail-fast $feats
      fi
      [ -z "$v_reserve" ] || variant_inline reserve_step
    fi
    if [ -n "$changed" ]; then
      p= lx=
      for c in $changed; do
        p="$p -p $c"
        case " $linux_only " in *" $c "*) lx="$lx $c" ;; esac
      done
      # What a changed crate's own features turn on is what its clippy needs, not those of what depends on it.
      feats=$(crate_features $changed)
      [ -z "$feats" ] || feats="--features $feats"
      run clippy "$lints" cargo clippy $p --offline --all-targets $feats -- -D warnings
    fi
    if [ -n "$sets_all" ]; then clippy_sets; elif [ -n "$changed" ]; then clippy_sets $changed; fi
    [ -z "$lx" ] || linux_check $lx
    [ -z "$changed$whole$lock$sweep_ci" ] || mac_check
    [ -z "$linux_ci" ] || ci_linux_tests
    [ -z "$sweep_ci" ] || sweep_tests
    [ -z "$pkg_clock" ] || clock_test
    [ -z "$pkg_scripts" ] || package_scripts_tests
    [ -z "$pkg_release" ] || release_script_test
    [ -z "$pkg_mac" ] || package_mac_tests
    flow_collect
    [ -z "$apps" ] || variant_inline apps_checks
    [ -z "$v_broker" ] || variant_inline probe_broker
    [ -z "$syslog_due" ] || variant_inline probe_syslog
    [ -z "$docs$docs_lint" ] || run docslint '' docslint check
    variants_collect
  fi
fi
# A test or a script that made something in the run's temporary directory and did not remove it.
left=$(ls -A "$priv")
if [ -n "$left" ]; then
  failed=1
  echo "leaves_nothing_in_the_temporary_directory exit 1"
  echo "  left in $priv (kilobytes, name):"
  find "$priv" -mindepth 1 -maxdepth 1 -exec du -sk {} + | sort -rn | head -20 | sed 's/^/  /'
else
  echo "leaves_nothing_in_the_temporary_directory exit 0"
fi
git status --short | head
date
echo "wall time: $(( $(date +%s) - started )) s"
exit $failed
