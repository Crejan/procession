#!/bin/sh
# The operator's hand test of preserve's SFTP backend, of its verbs on the site's target and of its daemon on a Mac, as
# one run with one log: what only a Mac shows, which is Apple's own ssh, ssh-agent and sshd under the backend, and a tree
# of a Mac file system backed up, restored, pruned, checked and tested by a restore (whose file-time comparison between a
# snapshot and the live file is what a Mac's file system decides). It runs the backend's integration test (tests/sftp.rs
# of p-reserve-core, which also makes a repository and backs up a tree over SFTP) against an sshd it starts as you, on a
# port of its own, in a work directory of its own, with throwaway keys; among them the relay of preserve's own agent
# socket, with Apple's ssh in front of it and a model in the place of pledge's XPC service (what only a Mac shows there:
# that the process id the system reads of that ssh's connection is its own); then the tests of the site's side of p-reserve:
# a Mac's preserve takes no [[target]], so every verb that opens a repository runs inside the test program, with a model
# of pledge's answer that names such an sshd, a state directory in the work directory and an ssh-agent that holds the key
# (your pledge is not asked); then the library tests of p-reserve-core, which hold the engine's own tests of prune, check
# and the restore test; then `preserve serve` as a process (tests/serve.rs of p-reserve): its socket and directory on a
# Mac's file system (modes 0600 and 0700, a dead daemon's socket replaced, a live one not), the peer read of the kernel
# through `getpeereid` and `LOCAL_PEERPID` (every request of the test passes through it), the conversation of the
# protocol, and what a Mac build says it can: `browse`, `questions`, `target-from-site`. No job of the daemon runs
# against a repository here, and no step asks your pledge. Nothing here puts a prompt on the screen. The build is the
# first compilation of the Objective-C that asks for your yes (mac/owner.m).
# A Unix socket's path is at most 103 bytes on a Mac, and $TMPDIR is too long for it, so the run makes a short directory
# of its own, /tmp/preserve-hand-XXXXXX, records it in the work directory and hands it to the tests as
# PRESERVE_TEST_SHORT_DIR: the test's daemon listens below it, and the relay tests' directories are made in it. By it the
# run knows its daemons from those of another run, which it neither counts nor ends.
# Nothing is installed, nothing outside the
# work directory, that short directory and the log is written, and your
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
# --undo       stops what the run started (sshd, ssh-agent, ssh under WORK, the daemons below its short directory) and
#              removes WORK and the short directory. A stopped run (Ctrl-C, a failed step) leaves both and maybe those
#              processes; run --undo with the same --work before the next try.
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
# WORK as pgrep and pkill read it, an extended regular expression: a Mac's $TMPDIR can hold a `+`.
WORK_RE=$(printf '%s' "$WORK/" | sed 's/[][\\.*^$+?(){}|]/\\&/g')
# The short directory of the run that WORK records; empty where there is none. Only a name this script makes counts.
short_dir() {
  [ -f "$WORK/.short-dir" ] || return 0
  d=$(cat "$WORK/.short-dir")
  case $d in
    /tmp/preserve-hand-??????) case ${d#/tmp/preserve-hand-} in *[!A-Za-z0-9]*) ;; *) printf '%s' "$d" ;; esac ;;
  esac
}
# The command line of a daemon of the run whose short directory is $1, and of no other run.
daemons_of() { printf 'preserve serve .*--socket-dir %s/' "$1"; }

if [ "$UNDO" = 1 ]; then
  # Before anything is ended: a WORK that this script did not make (--work is free) has nothing of the run in it.
  if [ -d "$WORK" ] && [ ! -f "$WORK/.made-by-sftp-run" ]; then
    echo "$WORK exists and was not made by this script; left alone" >&2
    exit 1
  fi
  # Only what runs from under WORK: the test's sshd and ssh-agent have WORK in their command line.
  if [ -d "$WORK" ]; then
    pkill -f "$WORK_RE" 2>/dev/null
    sleep 1
    pkill -9 -f "$WORK_RE" 2>/dev/null
  fi
  # the daemons of this run's tests, and what a stopped test left in the run's short directory
  SHORT=$(short_dir)
  if [ -n "$SHORT" ]; then
    pkill -f "$(daemons_of "$SHORT")" 2>/dev/null
    sleep 1
    pkill -9 -f "$(daemons_of "$SHORT")" 2>/dev/null
    if [ -d "$SHORT" ] && [ ! -h "$SHORT" ] && [ -O "$SHORT" ]; then rm -rf "$SHORT"; fi
    if [ -e "$SHORT" ] || pgrep -f "$(daemons_of "$SHORT")" >/dev/null 2>&1; then
      echo "something is left of $SHORT" >&2
      exit 1
    fi
  fi
  rm -rf "$WORK"
  if [ -e "$WORK" ] || pgrep -f "$WORK_RE" >/dev/null 2>&1; then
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
SHORT=$(mktemp -d /tmp/preserve-hand-XXXXXX) || exit 2
printf '%s\n' "$SHORT" >"$WORK/.short-dir" || exit 2
PRESERVE_TEST_SHORT_DIR=$SHORT
export PRESERVE_TEST_SHORT_DIR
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
note "short dir:   $SHORT"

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
  the_ssh_of_this_machine_reads_the_command_line_as_a_pinned_strict_one \
  ssh_logs_in_through_the_relay_which_serves_no_other_process_meanwhile; do
  if grep -q "^test $t \.\.\. ok" "$WORK/cargo.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done
# 5b. The site's side of preserve: the configuration rules, every verb on the site's target, the daemon's request, and
# the question before check and verify (with a model of the person: macOS shows nothing), and the daemon's prune, check
# and restore test with a fake engine: what follows a scheduled backup, what holds it, and what they say. TMPDIR is
# the work directory itself, which keeps the test's agent socket within the length a Mac allows a socket's path.
note "--- cargo test, the site's target"
(
  cd "$ROOT" &&
    PRESERVE_REQUIRE_SSHD=1 TMPDIR=$WORK CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve --features engine-tests --bin preserve -- --test-threads=1 site on_a_mac mac_configuration \
        scheduled_backup automatic_prune fixed_list follows_a_backup persons_yes
) >"$WORK/run.out" 2>&1
STATUS=$?
cat "$WORK/run.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test of the site's target exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  mac_configuration_names_no_target \
  mac_configuration_names_no_dump_source \
  check_and_verify_ask_on_a_mac \
  on_a_mac_the_target_gate_asks_the_server_that_pledge_names_now \
  on_a_mac_every_verb_takes_the_sites_target_from_pledge_before_it_opens_the_repository \
  on_a_mac_the_daemon_takes_the_target_from_pledge_and_gives_the_new_password_in_one_answer \
  on_a_mac_the_sites_limits_judge_the_last_backup_and_without_them_no_pair_is_ok \
  the_password_is_made_where_pledge_keeps_a_target_written_0600_given_once_and_never_replaced \
  each_use_asks_pledge_anew_and_pins_the_host_key_of_that_answer \
  the_control_socket_is_asked_backup_target_as_pledge_reads_it_and_its_codes_are_told_apart \
  backup_target_only_from_pledge \
  a_preserve_that_no_team_signed_asks_the_control_socket_and_says_so_each_time \
  what_keeps_a_repository_in_order_follows_a_scheduled_backup_and_no_requested_one \
  a_failed_check_holds_the_automatic_prune \
  a_maintenance_cause_is_a_word_from_a_fixed_list \
  a_hold_keeps_a_job_that_follows_a_backup_from_running \
  where_reading_needs_the_persons_yes_no_request_hands_a_peer_a_repositorys_contents; do
  if grep -q "^test .*$t \.\.\. ok" "$WORK/run.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done
# 5c. The engine's own tests of prune, check and the restore test, on this Mac's file system.
note "--- cargo test, the engine's prune, check and restore test"
(
  cd "$ROOT" &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo test -p p-reserve-core --features testing --lib -- --test-threads=1 --nocapture
) >"$WORK/maintain.out" 2>&1
STATUS=$?
cat "$WORK/maintain.out" >>"$LOG"
note "--- end of cargo test (exit code $STATUS)"
check "cargo test of p-reserve-core's library exits 0" "$([ "$STATUS" = 0 ] && echo 0 || echo 1)" "exit code $STATUS; the log has its output"
for t in \
  a_prune_forgets_by_the_policy_keeps_the_newest_and_what_stays_restores_and_checks_sound \
  a_policy_is_applied_to_each_tree_on_its_own_so_one_tree_cannot_use_up_anothers_snapshots \
  a_check_that_reads_the_data_finds_a_pack_damaged_in_place_and_the_parts_together_cover_the_repository \
  the_restore_test_compares_a_file_by_hash_skips_what_changed_since_and_fails_what_differs \
  the_restore_test_fails_when_the_snapshot_cannot_be_read_back \
  relay_answers_only_its_ssh \
  each_frame_is_one_message_to_pledge_and_none_over_the_limit_goes \
  where_pledge_gives_no_answer_ssh_loses_its_agent_and_the_words_say_why; do
  if grep -q "^test .*$t \.\.\. ok" "$WORK/maintain.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done

# 5d. preserve serve as a process: the socket, the peer and the protocol.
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
  a_job_that_began_and_never_ended_is_recorded_as_interrupted_before_the_daemon_serves; do
  if grep -q "^test $t \.\.\. ok" "$WORK/serve.out"; then r=0; else r=1; fi
  check "test $t" "$r" "did not pass"
done

if grep -q SKIPPED "$WORK/cargo.out" "$WORK/run.out" "$WORK/maintain.out" "$WORK/serve.out"; then r=1; else r=0; fi
check "no test said SKIPPED" "$r" "a test did not run: $(grep SKIPPED "$WORK/cargo.out" "$WORK/run.out" "$WORK/maintain.out" "$WORK/serve.out" | head -n 2 | tr '\n' ' ')"
if pgrep -f "$(daemons_of "$SHORT")" >/dev/null 2>&1; then r=1; else r=0; fi
check "no daemon of the run is still running" "$r" "run --undo"

# 6. What the run must not leave or change.
if [ -f "$KH" ]; then AFTER=$(shasum -a 256 <"$KH"); else AFTER=absent; fi
if [ "$BEFORE" = "$AFTER" ]; then r=0; else r=1; fi
check "$KH is as it was" "$r" "it changed"
sleep 1
if pgrep -f "$WORK_RE" >/dev/null 2>&1; then r=1; else r=0; fi
check "no sshd, ssh-agent or ssh of the run is still running" "$r" "run --undo"

if [ "$FAILED" = 0 ]; then
  say "all checks as expected, for commit $HEAD_COMMIT; the log is $LOG; now: sh $0 --undo"
  exit 0
fi
say "a check differed; the log is $LOG; then: sh $0 --undo"
exit 1
