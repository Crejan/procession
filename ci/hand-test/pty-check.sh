#!/bin/sh
# The operator's hand check of the terminal tests of p-ledge and p-ermit on a Mac as one run: the tests of both crates, built
# and run in a person's session, with a pseudo-terminal that must open (P_ERMIT_REQUIRE_PTY=1) and the session's own TMPDIR,
# must end by themselves and leave nothing behind. One record of it. What it runs, what it expects and what it cannot show
# are in the comments below. The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), with a quiet
# machine (no other test run of p-ledge at the same time), from the root of the checkout that is on the commit to check:
#   sh ci/hand-test/pty-check.sh
#   sh ci/hand-test/pty-check.sh --undo
# The record is for the commit the checkout is on, which the script finds and shows; it stops where tracked files differ from
# it. --commit says which commit it must be, for a script that calls this one; --heavy PATH and --stall SECONDS are below.
# Exit code: 0 every step as expected or to see, or the undo is done; 1 a step differed, the run stopped or something is
# left; 2 it could not start.
#
# The steps, each with the line it runs:
#   1 the checkout's commit (that of --commit where given), tracked files unchanged:  git rev-parse HEAD; git status --porcelain
#   2 the session: not root, not over ssh, TMPDIR is a directory of its own (it is not changed, only recorded)
#   3 the build, so that no compile is counted as a stand-still:
#       env P_ERMIT_REQUIRE_PTY=1 PL_TEST_RUN=$RUN CARGO_TARGET_DIR=$ROOT/target cargo test -p p-ermit -p p-ledge --offline --no-fail-fast --no-run
#   4 the run, which is stopped (and fails) if it prints nothing for STALL seconds, 120 unless --stall says another:
#       env P_ERMIT_REQUIRE_PTY=1 PL_TEST_RUN=$RUN CARGO_TARGET_DIR=$ROOT/target cargo test -p p-ermit -p p-ledge --offline --no-fail-fast
#   5 what it printed: exit status 0; every "test result:" line with 0 failed; the two tests that need a terminal
#     (a_child_whose_output_nobody_read_ends_when_killed_and_when_waited_for in p-ermit and
#     a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open in p-ledge) listed as ok, not ignored;
#     no line that names P_ERMIT_REQUIRE_PTY (that is a test that could not open a pty); how long after its last output
#     the run ended (to see)
#   6 what is left: no process of a program under $ROOT/target that was not running when the run began (a program that the
#     person started from the same target/ before is theirs: it is recorded at the start, left out here and never ended by
#     --undo), and no directory of this run in TMPDIR or /tmp: RUN is "r" and this script's process number, which the
#     tests of p-ledge put into the names of their directories (crates/p-ledge/src/testing/short_dir.rs). Directories of
#     another run are neither listed nor removed
# With --heavy PATH the two cargo lines run as "sh PATH env ...", the operator's lock for heavy commands; it may wait for a
# long time without output, so give --stall a larger value then.
# WHAT THIS DOES NOT SHOW: a test that returns early where no pty opens says nothing; P_ERMIT_REQUIRE_PTY=1 turns that into a
# failure, and step 5 looks for the two tests by name. That the hang is cured on every macOS is not shown, only this run on this
# Mac. A stand-still is judged by the output of cargo only; the seconds are counted every two. Valid for the commit it names.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../.." && pwd -P) || exit 2

TEST_ERMIT=a_child_whose_output_nobody_read_ends_when_killed_and_when_waited_for
TEST_LEDGE=a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open
BUILD_LIMIT=2400
RUN_LIMIT=3600

usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh ci/hand-test/pty-check.sh [--commit COMMIT] [--heavy PATH] [--stall SECONDS]
      builds and runs the tests of p-ermit and p-ledge with a pty that must open, looks at what they print, and says what
      they left. It makes no key and installs nothing; it writes into target/ of the checkout and into its record
  sh ci/hand-test/pty-check.sh --undo
      takes away what an earlier run left that this script made, and says what is still there
  --commit COMMIT   stop unless this checkout is on that commit; without it the run is for the commit the checkout is on
  --heavy PATH      the lock program for heavy commands, run as: sh PATH env ... cargo test ...
  --stall SECONDS   stop the run after this many seconds without output (default 120)
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run COMMIT='' HEAVY='' STALL=120 ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
    --heavy) [ "$#" -ge 2 ] || refuse "--heavy needs a path"; HEAVY=$2; shift 2 ;;
    --stall) [ "$#" -ge 2 ] || refuse "--stall needs a number of seconds"; STALL=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
[ -n "${HOME:-}" ] || refuse "HOME is not set"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/pty.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

if [ "$MODE" = run ]; then
  case "$STALL" in ''|*[!0-9]*|0) refuse "--stall is a number of seconds, more than 0" ;; esac
  if [ -n "$HEAVY" ]; then
    case "$HEAVY" in /*) ;; *) refuse "--heavy takes an absolute path" ;; esac
    [ -f "$HEAVY" ] || refuse "$HEAVY is no file"
  fi
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh ci/hand-test/pty-check.sh --undo"
  for tool in git cargo ps awk grep wc date sleep mktemp; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
fi

RECORD=$RECORDS/pty-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/pty-check.XXXXXX") || refuse "cannot make a temporary directory"
: > "$WORK/verdicts"
# The mark of this run in the names of the directories its tests make: only those are looked for, and removed.
RUN=r$$

STARTED=0 STEP='' DIFFS=0 PID='' INTR=0 WHY='' RC=0 QUIET=0

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }
# quote FILE: into the record only, with a mark in front of each line; the terminal gets what the step says about it.
quote() { sed 's/^/  | /' "$1" >> "$RECORD"; }

leave() {
  trap - EXIT
  rm -rf "$WORK"
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

begin() { STEP=$1; say ""; say "== step $1: $2"; }
differ() { DIFFS=$((DIFFS + 1)); say "differs: $*"; printf '%s: differs: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }
see() { say "to see: $*"; printf '%s: to see: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }

# -- what the run leaves ------------------------------------------------------------------------------------------------------
# procs: "PID COMMAND" of each process whose command starts with a path under this checkout's target/.
procs() {
  ps -axo pid=,command= | awk -v p="$ROOT/target/" '{ pid = $1; sub(/^ *[0-9]+ +/, ""); if (index($0, p) == 1) print pid " " $0 }'
}
# run_procs: what procs lists now, without what ran when the run began (the person's own, from the same target/).
run_procs() { procs | grep -vxF -f "$WORK/procs.before"; }
# pl_dirs: the directories in TMPDIR and /tmp that the tests of p-ledge made in this run, one a line. Never every pl-*:
# other runs make and use theirs at the same time.
pl_dirs() {
  for base in "${TMPDIR:-/tmp}" /tmp; do
    for d in "$base"/pl-"$RUN"-* "$base"/pl-it-"$RUN"-*; do [ -d "$d" ] && [ ! -L "$d" ] && printf '%s\n' "$d"; done
  done | sort -u
}

# save: what the undo needs, one fact a line: the checkout, the directories there were before, what was found left.
save() {
  { printf 'ROOT=%s\n' "$ROOT"; sed 's/^/B /' "$WORK/dirs.before" 2> /dev/null; cat "$WORK/left" 2> /dev/null; } > "$STATE"
}

# undo: takes away what the state file names as left (a process whose command is still what it was, a directory made after
# the run began and owned by this account), and says what is still there. The state names only what the run found left, never
# a program that ran before it.
undo() {
  STEP=undo
  [ -f "$STATE" ] || { say "no earlier run left a state file"; return 0; }
  : > "$WORK/still"
  while IFS= read -r line; do
    case "$line" in
      "P "*)
        rest=${line#P }; pid=${rest%% *}; cmd=${rest#* }
        now=$(procs | awk -v pid="$pid" '$1 == pid { sub(/^[0-9]+ /, ""); print; exit }')
        if [ "$now" = "$cmd" ]; then
          kill -TERM "$pid" 2> /dev/null; sleep 2
          now=$(procs | awk -v pid="$pid" '$1 == pid { print "x" }')
          [ -z "$now" ] || { kill -KILL "$pid" 2> /dev/null; sleep 1; }
          if [ -n "$(procs | awk -v pid="$pid" '$1 == pid { print "x" }')" ]; then echo "$line" >> "$WORK/still"; say "still running: $pid $cmd"; else say "ended: $pid $cmd"; fi
        fi ;;
      "D "*)
        dir=${line#D }
        case "$dir" in
          "${TMPDIR:-/tmp}"/pl-*|/tmp/pl-*) ;;
          *) say "not touched, it is no directory of the tests: $dir"; continue ;;
        esac
        if [ -d "$dir" ] && [ ! -L "$dir" ] && [ -O "$dir" ]; then
          rm -rf "$dir" 2> /dev/null
          if [ -e "$dir" ]; then echo "$line" >> "$WORK/still"; say "still there: $dir"; else say "removed: $dir"; fi
        fi ;;
    esac
  done < "$STATE"
  if [ -s "$WORK/still" ]; then
    { printf 'ROOT=%s\n' "$ROOT"; cat "$WORK/still"; } > "$STATE"
    return 1
  fi
  rm -f "$STATE"
  return 0
}

# -- one command, watched ----------------------------------------------------------------------------------------------------
now() { date +%s; }

# descendants PID: the processes PID started, and those they started, one a line.
descendants() {
  ps -axo pid=,ppid= | awk -v root="$1" '
    { kids[$2] = kids[$2] " " $1 }
    END {
      queue[1] = root; head = 1; tail = 1
      while (head <= tail) {
        n = split(kids[queue[head]], k, " ")
        for (i = 1; i <= n; i++) { queue[++tail] = k[i]; print k[i] }
        head++
      }
    }'
}
# end_tree PID: ends PID and what it started: TERM, then KILL for what is still there after three seconds. Processes that
# detached from it are not reached; step 6 looks for those.
end_tree() {
  list="$1 $(descendants "$1" | tr '\n' ' ')"
  # shellcheck disable=SC2086
  kill -TERM $list 2> /dev/null
  sleep 3
  # shellcheck disable=SC2086
  kill -KILL $list 2> /dev/null
}

# watch NAME LIMIT STALL CMD...: runs CMD with its output in $WORK/NAME.out, and ends it and what it started if the output
# stands still for STALL seconds or the whole takes LIMIT. RC is its exit status, WHY says why it was ended
# (empty if it ended by itself), QUIET the seconds from its last output to its end.
watch() {
  name=$1 limit=$2 stall=$3
  shift 3
  out=$WORK/$name.out
  : > "$out"
  WHY=''
  PID=starting  # an interrupt before PID is recorded only sets INTR, as one during the run does
  "$@" < /dev/null > "$out" 2>&1 &
  PID=$!
  start=$(now) last=$start size=0 shown=$start
  while kill -0 "$PID" 2> /dev/null; do
    sleep 2
    t=$(now)
    sz=$(wc -c < "$out" | tr -d ' ')
    if [ "$sz" != "$size" ]; then size=$sz; last=$t; fi
    if [ "$INTR" = 1 ]; then WHY="interrupted"; break; fi
    if [ $((t - last)) -ge "$stall" ]; then WHY="no output for $((t - last)) s (the limit is $stall), after: $(tail -n 1 "$out" | cut -c 1-160)"; break; fi
    if [ $((t - start)) -ge "$limit" ]; then WHY="took longer than $limit s"; break; fi
    if [ $((t - shown)) -ge 30 ]; then shown=$t; printf '  ... %s s, %s bytes of output\n' "$((t - start))" "$size"; fi
  done
  [ "$INTR" = 0 ] || WHY=${WHY:-interrupted}  # also where CMD ended before the loop looked
  [ -z "$WHY" ] || end_tree "$PID"
  wait "$PID" 2> /dev/null
  RC=$?
  QUIET=$(($(now) - last))
  PID=''
  quote "$out"
}


summary() {
  say ""
  say "== summary"
  if [ -s "$WORK/verdicts" ]; then
    while IFS= read -r line; do say "$line"; done < "$WORK/verdicts"
  fi
}

# stop MESSAGE: ends the run where it is: what it made is taken away, the verdicts are said.
stop() {
  trap '' HUP INT TERM
  STARTED=0
  [ -z "$PID" ] || end_tree "$PID"
  collect_left
  undo > /dev/null 2>&1 || say "something is left: sh ci/hand-test/pty-check.sh --undo"
  summary
  say "STOPPED: $1"
  leave 1
}

interrupted() { INTR=1; [ -n "$PID" ] || stop "interrupted${STEP:+ in step $STEP}"; }
at_exit() { if [ "$STARTED" = 1 ]; then stop "the script ended by itself, which is its fault"; fi; rm -rf "$WORK"; }

# collect_left: writes what is left since the run began into $WORK/left and the state file, says it.
collect_left() {
  : > "$WORK/left"
  run_procs | sed 's/^/P /' >> "$WORK/left"
  pl_dirs | while IFS= read -r d; do
    grep -qxF "$d" "$WORK/dirs.before" 2> /dev/null || printf 'D %s\n' "$d"
  done >> "$WORK/left"
  save
}

# -- the undo, alone ---------------------------------------------------------------------------------------------------------
if [ "$MODE" = undo ]; then
  say "== undo"
  if undo; then say "nothing this script made is left"; leave 0; fi
  say "something is still there: see above"
  leave 1
fi

trap at_exit EXIT
trap interrupted HUP INT TERM

{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "checkout: $ROOT"
  echo "commit named: ${COMMIT:-none, the commit of the checkout}"
  echo "HEAD: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null)"
  echo "system: $(uname -srm)"
  if command -v sw_vers > /dev/null 2>&1; then echo "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"; fi
  echo "cargo: $(cargo --version 2>&1)"
  echo "rustc: $(rustc --version 2>&1)"
  echo "TMPDIR: ${TMPDIR:-<unset>}"
  echo "stall limit: $STALL s; heavy: ${HEAVY:-none}"
  [ "$ANY_OS" = 0 ] || echo "NOT A MAC: --any-os was given; this record shows nothing of a Mac"
} | while IFS= read -r line; do say "$line"; done

pl_dirs > "$WORK/dirs.before"
procs > "$WORK/procs.before"
if [ -s "$WORK/procs.before" ]; then
  say "running before the run, under $ROOT/target/ (the person's own: left out of step 6, never ended by --undo):"
  while IFS= read -r line; do say "  $line"; done < "$WORK/procs.before"
fi
STARTED=1
save

# -- step 1 ------------------------------------------------------------------------------------------------------------------
begin 1 "the checkout is on the commit and its tracked files are unchanged"
head=$(git -C "$ROOT" rev-parse --verify HEAD 2> /dev/null) || stop "$ROOT is no checkout with a commit"
want=$(git -C "$ROOT" rev-parse --verify "${COMMIT:-$head}^{commit}" 2> /dev/null)
if [ -z "$want" ]; then
  stop "this checkout knows no commit $COMMIT"
elif [ "$want" != "$head" ]; then
  stop "this checkout is on $head, not on $COMMIT ($want)"
fi
say "this record is for the commit $head"
changes=$(git -C "$ROOT" status --porcelain --untracked-files=no 2> /dev/null)
if [ -n "$changes" ]; then
  printf '%s\n' "$changes" | while IFS= read -r l; do say "  $l"; done
  stop "tracked files differ from the commit, so the run would not be for it"
fi

# -- step 2 ------------------------------------------------------------------------------------------------------------------
begin 2 "the session"
if [ -n "${SSH_CONNECTION:-}${SSH_TTY:-}" ]; then
  differ "this is an ssh session; run it in a terminal of the logged-in session"
fi
if [ -z "${TMPDIR:-}" ] || [ ! -d "$TMPDIR" ]; then
  differ "TMPDIR is unset or no directory; the check is for the session's own"
else
  see "TMPDIR is $TMPDIR (${#TMPDIR} characters), as the session has it"
fi

# -- step 3 ------------------------------------------------------------------------------------------------------------------
cargo_test() { # the arguments after "cargo test": runs it as the page's line says, under the lock program if there is one
  if [ -n "$HEAVY" ]; then
    sh "$HEAVY" env P_ERMIT_REQUIRE_PTY=1 "PL_TEST_RUN=$RUN" "CARGO_TARGET_DIR=$ROOT/target" cargo test -p p-ermit -p p-ledge --offline --no-fail-fast "$@"
  else
    env P_ERMIT_REQUIRE_PTY=1 "PL_TEST_RUN=$RUN" "CARGO_TARGET_DIR=$ROOT/target" cargo test -p p-ermit -p p-ledge --offline --no-fail-fast "$@"
  fi
}
cd "$ROOT" || stop "cannot enter $ROOT"

begin 3 "the build"
say "+ cargo test -p p-ermit -p p-ledge --offline --no-fail-fast --no-run   (P_ERMIT_REQUIRE_PTY=1, PL_TEST_RUN=$RUN, CARGO_TARGET_DIR=$ROOT/target${HEAVY:+, under $HEAVY})"
watch build "$BUILD_LIMIT" "$BUILD_LIMIT" cargo_test --no-run
say "(exit $RC)"
[ -z "$WHY" ] || stop "the build was ended: $WHY"
if [ "$RC" != 0 ]; then
  tail -n 15 "$WORK/build.out" | while IFS= read -r l; do say "  | $l"; done
  stop "the build failed (exit $RC), so there is no run to judge"
fi

# -- step 4 ------------------------------------------------------------------------------------------------------------------
begin 4 "the run"
say "+ cargo test -p p-ermit -p p-ledge --offline --no-fail-fast   (P_ERMIT_REQUIRE_PTY=1, PL_TEST_RUN=$RUN, CARGO_TARGET_DIR=$ROOT/target${HEAVY:+, under $HEAVY})"
watch run "$RUN_LIMIT" "$STALL" cargo_test
say "(exit $RC; the whole output is in the record)"
RUN_RC=$RC
if [ -n "$WHY" ]; then
  differ "the run was ended: $WHY"
fi

# -- step 5 ------------------------------------------------------------------------------------------------------------------
begin 5 "what it printed"
OUT=$WORK/run.out
[ -n "$WHY" ] || { [ "$RUN_RC" = 0 ] || differ "cargo test exited $RUN_RC"; }
results=$(grep -c '^test result:' "$OUT")
say "test result lines: $results"
grep '^test result:' "$OUT" | while IFS= read -r l; do say "  $l"; done
[ "$results" -ge 2 ] || differ "fewer than two test result lines (one for each crate's tests at least); the run did not get through"
if grep '^test result:' "$OUT" | grep -qv ' 0 failed'; then differ "a test result line has failed tests"; fi
for t in "$TEST_ERMIT" "$TEST_LEDGE"; do
  if grep -Eq "^test .*$t \.\.\. ok\$" "$OUT"; then say "ok: $t"; else differ "$t is not listed as ok"; fi
done
if grep -q 'P_ERMIT_REQUIRE_PTY' "$OUT"; then
  differ "a test names P_ERMIT_REQUIRE_PTY: no pty could be opened"
  grep 'P_ERMIT_REQUIRE_PTY' "$OUT" | head -n 3 | while IFS= read -r l; do say "  | $l"; done
fi
if grep -q 'panicked at' "$OUT"; then
  say "panics in the output (a failed test is also counted above):"
  grep 'panicked at' "$OUT" | head -n 5 | while IFS= read -r l; do say "  | $l"; done
fi
see "the run ended $QUIET s after its last output"

# -- step 6 ------------------------------------------------------------------------------------------------------------------
begin 6 "what is left"
sleep 2
collect_left
if [ -s "$WORK/left" ]; then
  while IFS= read -r l; do say "  $l"; done < "$WORK/left"
  differ "the run left processes or directories (listed above)"
  if undo; then say "taken away"; else say "not all went: sh ci/hand-test/pty-check.sh --undo, then see the lines above"; fi
else
  say "no process under $ROOT/target and no directory of this run"
  rm -f "$STATE"
fi

STARTED=0
summary
if [ "$DIFFS" = 0 ]; then say "every step as expected, or to see"; leave 0; fi
say "$DIFFS step(s) differed"
leave 1
