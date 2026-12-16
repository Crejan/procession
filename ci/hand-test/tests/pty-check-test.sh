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
. "$HERE/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/pty-check-tests.XXXXXX") || { echo "STOP: no directory under ${TMPDIR:-/tmp}"; exit 2; }
# T is the directory as the system names it (on a Mac /tmp is a link to /private/tmp, and the script names its checkout by
# what pwd -P says). TL reaches the same directory through a link, as /tmp does on a Mac: the script is started by that
# path, and the stand-in for cargo holds it to the one it resolves.
T=$(cd "$T" && pwd -P) || { echo "STOP: no directory $T"; exit 2; }
TL=$T.lnk
ln -s "$T" "$TL" || { echo "STOP: no link to $T"; exit 2; }
trap 'pkill -f "$T/repo/target/" 2> /dev/null; pkill -f "$T/bin/hang-wait" 2> /dev/null; rm -f "${TL:?}"; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM
FAILED=0
ok() { echo "PASS: $*"; }
bad() { FAILED=1; echo "FAIL: $*"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
has() { if grep -qF -- "$3" "$2" 2> /dev/null; then ok "$1"; else bad "$1: '$3' is not in it"; sed 's/^/    | /' "$2"; fi; }
hasnot() { if grep -qF -- "$3" "$2" 2> /dev/null; then bad "$1: '$3' is in it"; else ok "$1"; fi; }

mkdir -p "$T/bin" "$T/home" "$T/tmp" "$T/repo/ci/hand-test"
cp "$SCRIPT" "$T/repo/ci/hand-test/pty-check.sh"
RUN=$TL/repo/ci/hand-test/pty-check.sh
( cd "$T/repo" && git init -q && git config user.email t@example.org && git config user.name t && echo a > file && \
  git add -A && git commit -q -m one ) || { echo "STOP: no repository"; exit 2; }
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
# What the hanging stand-in waits in: sleep under a name in this test's own directory, so that no other process is taken for
# it. A link, not a copy: macOS may kill a copy of a system program.
ln -s "$(command -v sleep)" "$T/bin/hang-wait" || { echo "STOP: no link to sleep"; exit 2; }
# What a leftover process waits at: it opens $T/execd first, which says that it runs under its own name, then a pipe
# nobody writes to.
mkfifo "$T/execd" "$T/never" || { echo "STOP: no pipes"; exit 2; }
# The clock of the case that stands still: time passes only in the script's own sleeps, and only once the stand-in has
# said that it hangs.
mkdir "$T/clock" || exit 2
cat > "$T/clock/sleep" <<'FAKE'
#!/bin/sh
[ ! -e "$CLOCK/hangs" ] || echo $(($(cat "$CLOCK/now") + $1)) > "$CLOCK/now"
/bin/sleep 0.05
FAKE
cat > "$T/clock/date" <<'FAKE'
#!/bin/sh
[ "$*" = +%s ] && exec cat "$CLOCK/now"
exec /bin/date "$@"
FAKE
chmod 755 "$T/clock/sleep" "$T/clock/date"
echo 1000 > "$T/clock/now"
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
  hang)
    echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... ok"
    : > "$CLOCK/hangs"
    # Longer than any wait of this test, so that only the script under test ends it.
    exec "$(dirname "$0")/hang-wait" 600 ;;
  leave)
    # one directory of this run, named as the tests name theirs, and two that another run made meanwhile
    mkdir -p "$FAKE_ROOT/target/debug" "$TMPDIR/pl-it-${PL_TEST_RUN:?}-1-leftover" "$TMPDIR/pl-it-2-of-another-run" "$TMPDIR/pl-r1-3-of-another-run"
    # a link, not a copy: macOS ends a copy of one of its programs
    ln -s "$(command -v cat)" "$FAKE_ROOT/target/debug/leftover"
    "$FAKE_ROOT/target/debug/leftover" "$FAKE_ROOT/../execd" "$FAKE_ROOT/../never" > /dev/null 2>&1 &
    : > "$FAKE_ROOT/../execd"
    ;;
esac
echo "test real_programs::a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open ... ok"
echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
exit 0
CARGO
chmod +x "$T/bin/cargo"
# The record names the version of rustc: here it is the stand-in's, never the one of the machine's toolchain.
printf '#!/bin/sh\necho "rustc 0.0 (stand-in)"\n' > "$T/bin/rustc"
chmod +x "$T/bin/rustc"

# go FAKE ARGS: runs the script's copy with the stand-in first on PATH, its own HOME and TMPDIR; FAKE says what the stand-in
# does. Its output in $T/out, status in RC. The switch is an argument, not a setting before the call: in the sh of a Mac a
# setting before a function stays set after the call.
go() {
  fake=$1; shift
  rm -rf "$T/home/procession-archives"
  PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$TL/tmp" FAKE_ROOT="$T/repo" FAKE="$fake" SSH_CONNECTION='' SSH_TTY='' \
    sh "$RUN" --any-os "$@" > "$T/out" 2>&1
  RC=$?
}
record() { ls "$T"/home/procession-archives/hand-checks/pty-*.log 2> /dev/null | head -n 1; }

echo "== syntax"
for sh in sh dash bash; do command -v $sh > /dev/null 2>&1 && { $sh -n "$SCRIPT" && ok "$sh -n pty-check.sh" || bad "$sh -n pty-check.sh"; }; done

echo "== refusals before anything runs"
go pass --commit "$COMMIT" --stall 0
same "--stall 0: exit 2" "$RC" 2
go pass --commit "$COMMIT" --heavy relative.sh
same "--heavy not absolute: exit 2" "$RC" 2
go pass --nonsense
same "an unknown argument: exit 2" "$RC" 2

echo "== no --commit: the run is for the commit the checkout is on"
go pass --stall "$HANG_GUARD"
same "no --commit: exit 0" "$RC" 0
has "no --commit: names the commit it is for" "$T/out" "this record is for the commit $COMMIT"

echo "== a run that passes"
go pass --commit "$COMMIT" --stall "$HANG_GUARD"
same "pass: exit 0" "$RC" 0
has "pass: both terminal tests listed ok" "$T/out" "ok: a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open"
has "pass: says every step as expected" "$T/out" "every step as expected, or to see"
has "pass: the record is the last line" "$T/out" "pty-"
same "pass: no state file stays" "$(ls "$T/home/procession-archives/hand-checks/" | grep -c state)" 0
has "pass: the record has the cargo output" "$(record)" "test result: ok. 2 passed"
has "pass: the record names the stand-in's rustc, not the machine's" "$(record)" "rustc: rustc 0.0 (stand-in)"

echo "== a terminal test that is ignored"
go skipped --commit "$COMMIT" --stall "$HANG_GUARD"
same "ignored: exit 1" "$RC" 1
has "ignored: names the test" "$T/out" "differs: a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open is not listed as ok"

echo "== a failed test and a pty that does not open"
go fail --commit "$COMMIT" --stall "$HANG_GUARD"
same "failed: exit 1" "$RC" 1
has "failed: the failed result line" "$T/out" "differs: a test result line has failed tests"
go nopty --commit "$COMMIT" --stall "$HANG_GUARD"
same "no pty: exit 1" "$RC" 1
has "no pty: says it" "$T/out" "differs: a test names P_ERMIT_REQUIRE_PTY: no pty could be opened"

echo "== a run that stands still is ended and fails"
# Everything the run starts holds descriptor 9, a pipe: its reader comes to its end only once all of that has ended.
mkfifo "$T/held" || exit 2
( cat "$T/held" > /dev/null; : > "$T/all-gone" ) &
PLAIN_PATH=$PATH
PATH=$T/clock:$PATH
CLOCK=$T/clock
export CLOCK
go hang --commit "$COMMIT" --stall 4 9> "$T/held"
PATH=$PLAIN_PATH
same "hang: exit 1" "$RC" 1
has "hang: says why" "$T/out" "differs: the run was ended: no output for"
if await "everything the run started to end" test -e "$T/all-gone"; then ok "hang: nothing of the fake is left"; else bad "hang: nothing of the fake is left"; fi

echo "== a run that leaves a process and a directory"
# A program that the person started from the same target/ before the run: not the run's, so it is neither listed nor ended.
mkdir -p "$T/repo/target/debug"
mkfifo "$T/execd2" "$T/never2" || exit 2
ln -sf "$(command -v cat)" "$T/repo/target/debug/theirs"
"$T/repo/target/debug/theirs" "$T/execd2" "$T/never2" > /dev/null 2>&1 &
THEIRS=$!
time_limit "$HANG_GUARD" sh -c ': > "$1"' sh "$T/execd2" || bad "the person's program never ran"
go leave --commit "$COMMIT" --stall "$HANG_GUARD"
same "leave: exit 1" "$RC" 1
has "leave: lists the process" "$T/out" "target/debug/leftover $T/repo/../execd"
has "leave: lists the directory" "$T/out" "-1-leftover"
has "leave: says it took them away" "$T/out" "taken away"
same "leave: the directory is gone" "$(ls "$T/tmp" | grep -c 'leftover')" 0
same "leave: the directories of another run stay" "$(ls "$T/tmp" | grep -c 'of-another-run')" 2
hasnot "leave: another run's directory is not listed" "$T/out" "of-another-run"
rm -rf "$T/tmp/pl-it-2-of-another-run" "$T/tmp/pl-r1-3-of-another-run"
same "leave: the process is gone" "$(ps -axo command= | grep -c "^$T/repo/target/debug/leftover")" 0
same "leave: no state file stays" "$(ls "$T/home/procession-archives/hand-checks/" | grep -c state)" 0
has "leave: a program that ran before the run is said at the start" "$T/out" "running before the run"
if grep -qE "^  P [0-9]+ .*target/debug/theirs" "$T/out"; then bad "leave: a program that ran before the run is not listed as left"; else ok "leave: a program that ran before the run is not listed as left"; fi
same "leave: a program of the person's from the same target/ is not ended by the run or its undo" "$(kill -0 $THEIRS 2> /dev/null && echo alive || echo gone)" alive
kill $THEIRS 2> /dev/null

echo "== the checkout is not the commit, or is changed"
go pass --commit HEAD~0 --stall "$HANG_GUARD"
same "HEAD names the commit: exit 0" "$RC" 0
( cd "$T/repo" && echo b > file2 && git add file2 && git commit -q -m two )
go pass --commit "$COMMIT" --stall "$HANG_GUARD"
same "another commit: exit 1" "$RC" 1
has "another commit: says so" "$T/out" "not on $COMMIT"
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
echo changed >> "$T/repo/file"
go pass --commit "$COMMIT" --stall "$HANG_GUARD"
same "changed file: exit 1" "$RC" 1
has "changed file: says so" "$T/out" "tracked files differ"
git -C "$T/repo" checkout -q file
go pass --commit nosuchcommit --stall "$HANG_GUARD"
same "unknown commit: exit 1" "$RC" 1

echo "== a state file from an earlier run"
mkdir -p "$T/home/procession-archives/hand-checks"
# A record is named by the second, and one that is there is refused: no record of an earlier case is in the way.
rm -f "$T"/home/procession-archives/hand-checks/pty-*.log
FAKE=pass PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$TL/tmp" sh "$RUN" --any-os --commit "$COMMIT" > /dev/null 2>&1
: > "$T/home/procession-archives/hand-checks/pty.state"
PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$TL/tmp" sh "$RUN" --any-os --commit "$COMMIT" > "$T/out" 2>&1
same "a state file: the run refuses, exit 2" "$?" 2
has "a state file: names the undo" "$T/out" "--undo"

echo "== --undo takes away what the state names, and only that"
mkdir -p "$T/tmp/pl-it-7-mine" "$T/tmp/pl-it-8-other" "$T/tmp/keep"
mkdir -p "$T/repo/target/debug"
# a link, not a copy, as in the stand-in for cargo above
ln -sf "$(command -v cat)" "$T/repo/target/debug/leftover"
"$T/repo/target/debug/leftover" "$T/execd" "$T/never" > /dev/null 2>&1 &
LPID=$!
# Opens once the process has opened the pipe: it runs as leftover by then.
time_limit "$HANG_GUARD" sh -c ': > "$1"' sh "$T/execd" || bad "the leftover process never ran"
rm -f "$T"/home/procession-archives/hand-checks/pty-*.log
printf 'ROOT=%s\nP %s %s\nD %s\nD %s\n' "$T/repo" "$LPID" "$T/repo/target/debug/leftover $T/execd $T/never" "$TL/tmp/pl-it-7-mine" "$TL/tmp/keep" \
  > "$T/home/procession-archives/hand-checks/pty.state"
PATH="$T/bin:$PATH" HOME="$T/home" TMPDIR="$TL/tmp" sh "$RUN" --any-os --undo > "$T/out" 2>&1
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
