#!/bin/sh
# Tests of the flow of ci/hand-test/pty-check.sh, on any system with sh, git and ps, against a stand-in for cargo:
#   sh ci/hand-test/tests/pty-check-test.sh
# What it shows: which verdict the script gives for a run that passes, that fails, that leaves out the terminal tests, that
# stands still, that leaves a process and a directory behind, for a checkout on another commit or with a changed file, and that
# --undo takes away what the script listed and nothing else. WHAT THIS DOES NOT TEST: cargo, the tests of p-ermit and p-ledge,
# a pty, macOS. The stand-in prints what the script reads; that cargo prints these lines is shown by the operator's run only.
# It writes under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/../pty-check.sh
T=$(mktemp -d "${TMPDIR:-/tmp}/pty-check-tests.XXXXXX") || { echo "STOP: no directory under ${TMPDIR:-/tmp}"; exit 2; }
trap 'pkill -f "$T/repo/target/" 2> /dev/null; pkill -f "$T/bin/hang-wait" 2> /dev/null; rm -rf "${T:?}"' EXIT
FAILED=0
ok() { echo "PASS: $*"; }
bad() { FAILED=1; echo "FAIL: $*"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
has() { if grep -qF -- "$3" "$2" 2> /dev/null; then ok "$1"; else bad "$1: '$3' is not in it"; sed 's/^/    | /' "$2"; fi; }
hasnot() { if grep -qF -- "$3" "$2" 2> /dev/null; then bad "$1: '$3' is in it"; else ok "$1"; fi; }

mkdir -p "$T/bin" "$T/home" "$T/tmp" "$T/repo/ci/hand-test"
cp "$SCRIPT" "$T/repo/ci/hand-test/pty-check.sh"
( cd "$T/repo" && git init -q && git config user.email t@example.org && git config user.name t && echo a > file && \
  git add -A && git commit -q -m one ) || { echo "STOP: no repository"; exit 2; }
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
# What the hanging stand-in waits in: sleep under a name in this test's own directory, so that no other process is taken for
# it. A link, not a copy: macOS may kill a copy of a system program.
ln -s "$(command -v sleep)" "$T/bin/hang-wait" || { echo "STOP: no link to sleep"; exit 2; }
# The stand-in for cargo: FAKE says what the run does.
cat > "$T/bin/cargo" <<'CARGO'
#!/bin/sh
if [ "${1:-}" = --version ]; then echo "cargo 0.0 (stand-in)"; exit 0; fi
case " $* " in *" --no-run "*) echo "   Compiling p-ledge"; exit "${FAKE_BUILD_RC:-0}" ;; esac
[ "${P_ERMIT_REQUIRE_PTY:-}" = 1 ] || { echo "P_ERMIT_REQUIRE_PTY is not set"; exit 9; }
[ "${CARGO_TARGET_DIR:-}" = "$FAKE_ROOT/target" ] || { echo "CARGO_TARGET_DIR is $CARGO_TARGET_DIR"; exit 9; }
echo "running 2 tests"
echo "test pty::tests::a_child_whose_output_nobody_read_ends_when_killed_and_when_waited_for ... ok"
echo "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
case "${FAKE:-pass}" in
  pass) ;;
  skipped) echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... ignored"; echo "test result: ok. 0 passed; 0 failed; 1 ignored"; exit 0 ;;
  fail) echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... FAILED"; echo "test result: FAILED. 0 passed; 1 failed; 0 ignored"; exit 101 ;;
  nopty) echo "P_ERMIT_REQUIRE_PTY is set and this environment does not allow opening a pty"; exit 101 ;;
  hang) echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... ok"; "$(dirname "$0")/hang-wait" 100 ;;
  leave)
    # one directory of this run, named as the tests name theirs, and two that another run made meanwhile
    mkdir -p "$FAKE_ROOT/target/debug" "$TMPDIR/pl-it-${PL_TEST_RUN:?}-1-leftover" "$TMPDIR/pl-it-2-of-another-run" "$TMPDIR/pl-r1-3-of-another-run"
    cp "$(command -v sleep)" "$FAKE_ROOT/target/debug/leftover"
    "$FAKE_ROOT/target/debug/leftover" 300 > /dev/null 2>&1 &
    ;;
esac
echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... ok"
echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
exit 0
CARGO
chmod +x "$T/bin/cargo"

# go ARGS: runs the script's copy with the stand-in first on PATH, its own HOME and TMPDIR; its output in $T/out, status in RC.
go() {
  rm -rf "$T/home/procession-archives"
  PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$T/tmp" FAKE_ROOT="$T/repo" FAKE="${FAKE:-pass}" SSH_CONNECTION='' SSH_TTY='' \
    sh "$T/repo/ci/hand-test/pty-check.sh" --any-os "$@" > "$T/out" 2>&1
  RC=$?
}
record() { ls "$T"/home/procession-archives/hand-checks/pty-*.log 2> /dev/null | head -n 1; }

echo "== syntax"
for sh in sh dash bash; do command -v $sh > /dev/null 2>&1 && { $sh -n "$SCRIPT" && ok "$sh -n pty-check.sh" || bad "$sh -n pty-check.sh"; }; done

echo "== refusals before anything runs"
FAKE=pass go --commit "$COMMIT" --stall 0
same "--stall 0: exit 2" "$RC" 2
FAKE=pass go --commit "$COMMIT" --heavy relative.sh
same "--heavy not absolute: exit 2" "$RC" 2
FAKE=pass go --nonsense
same "an unknown argument: exit 2" "$RC" 2

echo "== no --commit: the run is for the commit the checkout is on"
FAKE=pass go --stall 10
same "no --commit: exit 0" "$RC" 0
has "no --commit: names the commit it is for" "$T/out" "this record is for the commit $COMMIT"

echo "== a run that passes"
FAKE=pass go --commit "$COMMIT" --stall 10
same "pass: exit 0" "$RC" 0
has "pass: both terminal tests listed ok" "$T/out" "ok: a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open"
has "pass: says every step as expected" "$T/out" "every step as expected, or to see"
has "pass: the record is the last line" "$T/out" "pty-"
same "pass: no state file stays" "$(ls "$T/home/procession-archives/hand-checks/" | grep -c state)" 0
has "pass: the record has the cargo output" "$(record)" "test result: ok. 2 passed"

echo "== a terminal test that is ignored"
FAKE=skipped go --commit "$COMMIT" --stall 10
same "ignored: exit 1" "$RC" 1
has "ignored: names the test" "$T/out" "differs: a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open is not listed as ok"

echo "== a failed test and a pty that does not open"
FAKE=fail go --commit "$COMMIT" --stall 10
same "failed: exit 1" "$RC" 1
has "failed: the failed result line" "$T/out" "differs: a test result line has failed tests"
FAKE=nopty go --commit "$COMMIT" --stall 10
same "no pty: exit 1" "$RC" 1
has "no pty: says it" "$T/out" "differs: a test names P_ERMIT_REQUIRE_PTY: no pty could be opened"

echo "== a run that stands still is ended and fails"
FAKE=hang go --commit "$COMMIT" --stall 4
same "hang: exit 1" "$RC" 1
has "hang: says why" "$T/out" "differs: the run was ended: no output for"
same "hang: nothing of the fake is left" "$(pgrep -f "$T/bin/hang-wait" | wc -l | tr -d ' ')" 0

echo "== a run that leaves a process and a directory"
FAKE=leave go --commit "$COMMIT" --stall 10
same "leave: exit 1" "$RC" 1
has "leave: lists the process" "$T/out" "target/debug/leftover 300"
has "leave: lists the directory" "$T/out" "-1-leftover"
has "leave: says it took them away" "$T/out" "taken away"
same "leave: the directory is gone" "$(ls "$T/tmp" | grep -c 'leftover')" 0
same "leave: the directories of another run stay" "$(ls "$T/tmp" | grep -c 'of-another-run')" 2
hasnot "leave: another run's directory is not listed" "$T/out" "of-another-run"
rm -rf "$T/tmp/pl-it-2-of-another-run" "$T/tmp/pl-r1-3-of-another-run"
same "leave: the process is gone" "$(ps -axo command= | grep -c "^$T/repo/target/debug/leftover")" 0
same "leave: no state file stays" "$(ls "$T/home/procession-archives/hand-checks/" | grep -c state)" 0

echo "== the checkout is not the commit, or is changed"
FAKE=pass go --commit HEAD~0 --stall 10
same "HEAD names the commit: exit 0" "$RC" 0
( cd "$T/repo" && echo b > file2 && git add file2 && git commit -q -m two )
FAKE=pass go --commit "$COMMIT" --stall 10
same "another commit: exit 1" "$RC" 1
has "another commit: says so" "$T/out" "not on $COMMIT"
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
echo changed >> "$T/repo/file"
FAKE=pass go --commit "$COMMIT" --stall 10
same "changed file: exit 1" "$RC" 1
has "changed file: says so" "$T/out" "tracked files differ"
git -C "$T/repo" checkout -q file
FAKE=pass go --commit nosuchcommit --stall 10
same "unknown commit: exit 1" "$RC" 1

echo "== a state file from an earlier run"
mkdir -p "$T/home/procession-archives/hand-checks"
FAKE=pass PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$T/tmp" sh "$T/repo/ci/hand-test/pty-check.sh" --any-os --commit "$COMMIT" > /dev/null 2>&1
: > "$T/home/procession-archives/hand-checks/pty.state"
PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$T/tmp" sh "$T/repo/ci/hand-test/pty-check.sh" --any-os --commit "$COMMIT" > "$T/out" 2>&1
same "a state file: the run refuses, exit 2" "$?" 2
has "a state file: names the undo" "$T/out" "--undo"

echo "== --undo takes away what the state names, and only that"
mkdir -p "$T/tmp/pl-it-7-mine" "$T/tmp/pl-it-8-other" "$T/tmp/keep"
cp "$(command -v sleep)" "$T/repo/target/debug/leftover" 2> /dev/null || { mkdir -p "$T/repo/target/debug"; cp "$(command -v sleep)" "$T/repo/target/debug/leftover"; }
"$T/repo/target/debug/leftover" 300 > /dev/null 2>&1 &
LPID=$!
sleep 1
printf 'ROOT=%s\nP %s %s\nD %s\nD %s\n' "$T/repo" "$LPID" "$T/repo/target/debug/leftover 300" "$T/tmp/pl-it-7-mine" "$T/tmp/keep" \
  > "$T/home/procession-archives/hand-checks/pty.state"
PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$T/tmp" sh "$T/repo/ci/hand-test/pty-check.sh" --any-os --undo > "$T/out" 2>&1
same "undo: exit 0" "$?" 0
same "undo: the listed process is ended" "$(kill -0 $LPID 2> /dev/null && echo alive || echo gone)" gone
same "undo: the listed directory is removed" "$([ -d "$T/tmp/pl-it-7-mine" ] && echo there || echo gone)" gone
same "undo: a pl-* directory it was not told of stays" "$([ -d "$T/tmp/pl-it-8-other" ] && echo there || echo gone)" there
same "undo: a directory that is no test's stays" "$([ -d "$T/tmp/keep" ] && echo there || echo gone)" there
has "undo: says it did not touch it" "$T/out" "not touched, it is no directory of the tests"
same "undo: the state file is gone" "$([ -e "$T/home/procession-archives/hand-checks/pty.state" ] && echo there || echo gone)" gone

echo
if [ "$FAILED" = 0 ]; then echo "all passed"; exit 0; fi
echo "FAILED"; exit 1
