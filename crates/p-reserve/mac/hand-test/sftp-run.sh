#!/bin/sh
# The operator's hand test of preserve's SFTP backend, of its writing and maintaining verbs and of its daemon on a
# Mac, as one run with one log: what only a Mac shows, which is Apple's own ssh and sshd under the backend, and a tree
# of a Mac file system backed up, recorded and restored, then pruned, checked and tested by a restore (whose file-time
# comparison between a snapshot and the live file is what a Mac's file system decides). It runs the backend's
# integration test (tests/sftp.rs of p-reserve-core, which also makes a repository and backs up a tree over SFTP)
# against an sshd it starts as you, on a port of its own, in a work directory of its own, with throwaway keys; then
# `preserve run` and `preserve reprovision` as processes (tests/run.rs of p-reserve) against a repository in the work
# directory; then `preserve prune`, `check` and `verify` as processes (tests/maintain.rs of p-reserve, and the library
# tests of p-reserve-core, which hold the engine's own tests of the three); then `preserve serve` as a process
# (tests/serve.rs of p-reserve): its socket and directory on a Mac's file system (modes 0600 and 0700, a dead
# daemon's socket replaced, a live one not), the peer read of the kernel through `getpeereid` and `LOCAL_PEERPID`
# (every request of the test passes through it), the conversation of the protocol, and a backup and a reprovision
# as jobs that go on when their client leaves; and what a Mac build says of browsing: `browse` and `questions` are in
# `can` and the snapshots are listed. No step reads or restores through `preserve` or its daemon, which would ask for
# your yes: nothing here puts a prompt on the screen, and where a test restores, the engine does it directly. The
# build is the first compilation of the Objective-C that asks (mac/owner.m).
# The test's daemon listens in /tmp/preserve-serve-test-XXXXXX (a
# Unix socket's path is at most 103 bytes on a Mac, and $TMPDIR is too long for it), made and removed by the test.
# Nothing is installed, nothing outside the
# work directory and the log is written, and your
# ~/.ssh/known_hosts is checked to be as it was. The first run builds the crate and its dependencies (several
# minutes, a few GB in the work directory); no other step needs a quiet machine.
#
# On the Mac, in Terminal, from the root of a checkout of the commit under test:
#   sh crates/p-reserve/mac/hand-test/sftp-run.sh --commit COMMIT [--work DIR] [--log FILE] [--target-dir DIR] [--any-os]
#   sh crates/p-reserve/mac/hand-test/sftp-run.sh --undo [--work DIR]
# --work       default ${TMPDIR:-/tmp}/preserve-sftp-hand-test (the name must end so); everything the run makes is under it.
# --log        default ${TMPDIR:-/tmp}/preserve-sftp-hand-test.log; the record of the run, kept by --undo.
# --target-dir cargo's build directory; default WORK/target, so that --undo removes it too.
# --any-os     run on a machine that is not a Mac (to try the script itself); the record then says so.
# --undo       stops what the run started (sshd, ssh-agent, ssh under WORK) and removes WORK. A stopped run (Ctrl-C, a
#              failed step) leaves WORK and maybe those processes; run --undo before the next try.
# Prints one line per check, `ok` or `DIFFERS`, and the log holds the commands' own output.
# Exit code: 0 every check as expected, or the undo is done; 1 a check differed or something is left; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

COMMIT=
WORK=${TMPDIR:-/tmp}
WORK=${WORK%/}/preserve-sftp-hand-test
LOG=${TMPDIR:-/tmp}
LOG=${LOG%/}/preserve-sftp-hand-test.log
TARGET=
UNDO=0
ANY=0
while [ $# -gt 0 ]; do
  case $1 in
    --commit) [ $# -ge 2 ] || { echo "--commit needs a value" >&2; exit 2; }; COMMIT=$2; shift 2 ;;
    --work) [ $# -ge 2 ] || { echo "--work needs a value" >&2; exit 2; }; WORK=${2%/}; shift 2 ;;
    --log) [ $# -ge 2 ] || { echo "--log needs a value" >&2; exit 2; }; LOG=$2; shift 2 ;;
    --target-dir) [ $# -ge 2 ] || { echo "--target-dir needs a value" >&2; exit 2; }; TARGET=$2; shift 2 ;;
    --undo) UNDO=1; shift ;;
    --any-os) ANY=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case $WORK in
  /*preserve-sftp-hand-test) ;;
  *) echo "--work must be an absolute path ending in preserve-sftp-hand-test: $WORK" >&2; exit 2 ;;
esac
[ -n "$TARGET" ] || TARGET=$WORK/target

if [ "$UNDO" = 1 ]; then
  # Only what runs from under WORK: the test's sshd and ssh-agent have WORK in their command line.
  pkill -f "$WORK/" 2>/dev/null
  sleep 1
  pkill -9 -f "$WORK/" 2>/dev/null
  # the test's daemon, and what a stopped test left of its socket's directory (only what the test makes there)
  pkill -f "preserve serve .*--socket-dir /tmp/preserve-serve-test-" 2>/dev/null
  for d in /tmp/preserve-serve-test-*; do
    [ -d "$d" ] || continue
    rm -f "$d/s/p-reserve.sock"
    rmdir "$d/s" "$d" 2>/dev/null
  done
  if [ -d "$WORK" ] && [ ! -f "$WORK/.made-by-sftp-run" ]; then
    echo "$WORK exists and was not made by this script; left alone" >&2
    exit 1
  fi
  rm -rf "$WORK"
  if [ -e "$WORK" ] || pgrep -f "$WORK/" >/dev/null 2>&1; then
    echo "something is left under $WORK" >&2
    exit 1
  fi
  echo "undone: $WORK is gone and nothing runs from it; the log $LOG is kept"
  exit 0
fi

[ -n "$COMMIT" ] || { echo "--commit COMMIT is required: the commit this run is for" >&2; exit 2; }
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd -P) || exit 2
[ -f "$ROOT/crates/p-reserve-core/tests/sftp.rs" ] || { echo "not in a checkout that has the test: $ROOT" >&2; exit 2; }
if [ -e "$WORK" ]; then
  echo "$WORK exists: a run was stopped; run --undo first" >&2
  exit 2
fi
mkdir -p "$WORK/tmp" || exit 2
: >"$WORK/.made-by-sftp-run"
: >"$LOG" || exit 2

FAILED=0
say() { printf '%s\n' "$*" | tee -a "$LOG"; }
note() { printf '%s\n' "$*" >>"$LOG"; }
check() { # name, ok (0 or 1), what was seen
  if [ "$2" = 0 ]; then say "ok      $1"; else say "DIFFERS $1: $3"; FAILED=1; fi
}

note "preserve SFTP backend, hand test of a Mac"
note "date:        $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
note "work:        $WORK"
note "target dir:  $TARGET"

# 1. The machine.
OS=$(uname -s)
note "uname:       $(uname -a)"
[ "$OS" = Darwin ] && note "sw_vers:     $(sw_vers 2>&1 | tr '\n' ' ')"
if [ "$OS" = Darwin ] || [ "$ANY" = 1 ]; then r=0; else r=1; fi
check "this is a Mac" "$r" "uname says $OS (--any-os runs it anyway)"

# 2. The commit under test, and that the tree is it.
HEAD_COMMIT=$(git -C "$ROOT" rev-parse HEAD 2>&1)
note "HEAD:        $HEAD_COMMIT"
case $HEAD_COMMIT in "$COMMIT"*) r=0 ;; *) r=1 ;; esac
check "the checkout is commit $COMMIT" "$r" "HEAD is $HEAD_COMMIT"
DIRTY=$(git -C "$ROOT" status --porcelain -- crates Cargo.lock 2>&1)
if [ -z "$DIRTY" ]; then r=0; else r=1; fi
check "no change to crates or Cargo.lock in the checkout" "$r" "$(printf '%s' "$DIRTY" | head -n 3 | tr '\n' ' ')"

# 3. The programs the test runs.
note "ssh:         $(/usr/bin/ssh -V 2>&1)"
for p in /usr/bin/ssh /usr/sbin/sshd /usr/bin/ssh-keygen /usr/bin/ssh-agent /usr/bin/ssh-add; do
  if [ -x "$p" ]; then r=0; else r=1; fi
  check "$p is there" "$r" "not executable"
done
if command -v cargo >/dev/null 2>&1; then r=0; note "cargo:       $(cargo --version 2>&1)"; else r=1; fi
check "cargo is on the path" "$r" "no cargo; install the Rust toolchain of the workspace"

# 4. Your own known_hosts is not touched by the run.
KH=$HOME/.ssh/known_hosts
if [ -f "$KH" ]; then BEFORE=$(shasum -a 256 <"$KH"); else BEFORE=absent; fi

# 5. The test itself: with the strict mode, so that a test that could not run is a failure and not a pass.
note "--- cargo test"
(
  cd "$ROOT" &&
    PRESERVE_REQUIRE_SSHD=1 TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve-core --features testing --test sftp -- --test-threads=1 --nocapture
) >"$WORK/cargo.out" 2>&1
STATUS=$?
cat "$WORK/cargo.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  a_repository_is_made_written_read_and_restored_over_sftp_with_a_pinned_host_key \
  a_repository_is_made_and_a_tree_backed_up_over_sftp_and_nothing_is_made_where_absence_is_not_proven \
  a_host_key_other_than_the_pinned_one_ends_the_connection_and_the_pinned_file_stays_as_it_was \
  an_agent_signs_for_a_key_of_which_only_the_public_half_is_named_and_no_agent_means_no_key \
  the_ssh_of_this_machine_reads_the_command_line_as_a_pinned_strict_one; do
  if grep -q "^test $t \.\.\. ok" "$WORK/cargo.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done
# 5b. preserve run and preserve reprovision as processes, on this Mac's file system (the engine and its test helper).
note "--- cargo test, preserve run and reprovision"
(
  cd "$ROOT" &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve --features engine-tests --test run -- --test-threads=1 --nocapture
) >"$WORK/run.out" 2>&1
STATUS=$?
cat "$WORK/run.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test of preserve run and reprovision exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  a_run_stores_the_tree_records_the_pair_and_leaves_no_marker_and_what_it_stored_restores \
  a_pair_that_fails_is_named_and_recorded_and_does_not_stop_the_others \
  a_job_that_began_and_never_ended_is_found_at_the_next_run_and_recorded_as_interrupted \
  reprovision_makes_the_repository_once_and_does_not_guess_where_it_cannot_tell; do
  if grep -q "^test $t \.\.\. ok" "$WORK/run.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done
# 5c. preserve prune, check and verify as processes, and the engine's tests of them, on this Mac's file system.
note "--- cargo test, preserve prune, check and verify"
(
  cd "$ROOT" &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve --features engine-tests --test maintain -- --test-threads=1 --nocapture &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve-core --features testing --lib -- --test-threads=1 --nocapture
) >"$WORK/maintain.out" 2>&1
STATUS=$?
cat "$WORK/maintain.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test of preserve prune, check and verify exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  a_prune_forgets_by_the_targets_policy_and_what_stays_restores_and_a_dry_run_and_a_target_without_a_policy_change_nothing \
  a_check_reads_the_data_back_and_a_pack_damaged_in_place_makes_it_fail_with_the_engines_words_on_stderr_only \
  the_restore_test_proves_a_file_and_says_so_when_it_could_prove_nothing_and_fails_what_differs \
  the_restore_test_of_a_source_that_was_never_backed_up_fails \
  a_retention_that_keeps_nothing_or_a_check_of_no_parts_is_refused_when_the_configuration_is_read \
  a_prune_forgets_by_the_policy_keeps_the_newest_and_what_stays_restores_and_checks_sound \
  a_policy_is_applied_to_each_tree_on_its_own_so_one_tree_cannot_use_up_anothers_snapshots \
  a_check_that_reads_the_data_finds_a_pack_damaged_in_place_and_the_parts_together_cover_the_repository \
  the_restore_test_compares_a_file_by_hash_skips_what_changed_since_and_fails_what_differs \
  the_restore_test_fails_when_the_snapshot_cannot_be_read_back; do
  if grep -q "^test .*$t \.\.\. ok" "$WORK/maintain.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done

# 5d. preserve serve as a process: the socket, the peer, the protocol, and the jobs.
note "--- cargo test, preserve serve"
(
  cd "$ROOT" &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve --features engine-tests --test serve -- --test-threads=1 --nocapture
) >"$WORK/serve.out" 2>&1
STATUS=$?
cat "$WORK/serve.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test of preserve serve exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  the_socket_and_its_directory_are_private_and_a_live_daemon_is_not_replaced_but_a_dead_ones_socket_is \
  a_signal_ends_the_daemon_cleanly_and_removes_its_socket \
  the_conversation_follows_the_protocol_page_and_strictness_does_not_cost_the_connection \
  a_job_that_began_and_never_ended_is_recorded_as_interrupted_before_the_daemon_serves \
  with_the_engine::a_backup_asked_over_the_socket_is_a_job_that_stores_the_tree_and_records_the_pair \
  with_the_engine::a_job_goes_on_when_the_client_that_asked_for_it_is_gone \
  with_the_engine::what_a_snapshot_holds_is_read_from_the_open_repository_and_a_name_is_handed_back_as_it_was_given \
  with_the_engine::a_snapshot_stored_after_the_repository_was_opened_is_read_after_one_reopen \
  with_the_engine::a_wrong_password_and_a_repository_that_is_not_there_are_named; do
  if grep -q "^test $t \.\.\. ok" "$WORK/serve.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done

if grep -q SKIPPED "$WORK/cargo.out" "$WORK/run.out" "$WORK/maintain.out" "$WORK/serve.out"; then r=1; else r=0; fi
check "no test said SKIPPED" "$r" "a test did not run: $(grep SKIPPED "$WORK/cargo.out" "$WORK/run.out" "$WORK/maintain.out" "$WORK/serve.out" | head -n 2 | tr '\n' ' ')"
if pgrep -f "preserve serve .*--socket-dir /tmp/preserve-serve-test-" >/dev/null 2>&1; then r=1; else r=0; fi
check "no daemon of the run is still running" "$r" "run --undo"

# 6. What the run must not leave or change.
if [ -f "$KH" ]; then AFTER=$(shasum -a 256 <"$KH"); else AFTER=absent; fi
if [ "$BEFORE" = "$AFTER" ]; then r=0; else r=1; fi
check "$KH is as it was" "$r" "it changed"
sleep 1
if pgrep -f "$WORK/" >/dev/null 2>&1; then r=1; else r=0; fi
check "no sshd, ssh-agent or ssh of the run is still running" "$r" "run --undo"

if [ "$FAILED" = 0 ]; then
  say "all checks as expected, for commit $HEAD_COMMIT; the log is $LOG; now: sh $0 --undo"
  exit 0
fi
say "a check differed; the log is $LOG; then: sh $0 --undo"
exit 1
