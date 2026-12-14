#!/bin/sh
# The undo of sftp-run.sh, against processes that stand in for what the run starts and for what the person runs. It runs on
# Linux and starts none of the run's real steps. It shows one thing:
#   a_hand_run_ends_and_removes_only_what_it_made: --undo ends nothing under a --work that the script did not make, and under
#   one that it made only what names that directory or the run's short directory; a daemon of another run's short directory
#   and a program of the person's own survive it.
#   sh crates/p-reserve/mac/hand-test/tests/sftp-run-test.sh
set -u
LC_ALL=C
export LC_ALL
unset CDPATH

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
HAND=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/sftp-run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
# The short directories of the test: the run's and another run's, made under /tmp as the script names them, and removed by
# their own names.
SHORT=$(mktemp -d /tmp/preserve-hand-XXXXXX) || exit 2
OTHER=$(mktemp -d /tmp/preserve-hand-XXXXXX) || exit 2
trap 'pkill -9 -f "$T/" 2> /dev/null; pkill -9 -f "$OTHER/" 2> /dev/null; rm -rf "${T:?}" "${SHORT:?}" "${OTHER:?}"' EXIT
# A signal ends the test through that trap too, so that no stand-in outlives a test that was interrupted.
trap 'exit 1' HUP INT TERM
mkdir "$T/home" "$T/tmp" || exit 2
HOME=$T/home
export HOME

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 15 "$T/out" | sed 's/^/  | /'; fi; }

W=$T/tmp/preserve-sftp-hand-test
SCRIPT=$HAND/sftp-run.sh
undo_at() {
  (ulimit -t 60; ulimit -f 20000; TMPDIR=$T/tmp sh "$SCRIPT" --undo --work "$1" --log "$T/log") > "$T/out" 2>&1
  RC=$?
}
said() { grep -qF -- "$1" "$T/out"; }
# A program that runs under that path, as a program of a person does: a link to sleep, so that the command line starts with
# it (a link, not a copy: a Mac ends a copy of one of its programs at its start). It ends by itself after 600 s; the trap at
# the top ends every such process under this test's directory at every exit.
program_at() {
  mkdir -p "$(dirname "$1")" && { [ -e "$1" ] || ln -s "$(command -v sleep)" "$1"; } && ("$1" 600 > /dev/null 2>&1 &)
}
alive() { pgrep -f "$1" > /dev/null 2>&1; }

NAME=a_hand_run_ends_and_removes_only_what_it_made

# A --work that the script did not make: nothing under it is ended or removed.
FOREIGN=$T/persons/preserve-sftp-hand-test
program_at "$FOREIGN/bin/their-program"
echo note > "$FOREIGN/note"
(tail -f "$FOREIGN/note" > /dev/null 2>&1 &)
undo_at "$FOREIGN"
check "$NAME: a --work that the script did not make is left alone, with what runs under it" \
  '[ "$RC" = 1 ] && said "was not made by this script" && alive "^$FOREIGN/bin/their-program" && alive "^tail -f $FOREIGN/note" && [ -e "$FOREIGN/note" ]'

# A --work that it made, with a short directory: what names them ends; a daemon of another run's short directory and a
# program of the person's own do not.
mkdir -p "$W"
: > "$W/.made-by-sftp-run"
printf '%s\n' "$SHORT" > "$W/.short-dir"
echo note > "$W/note"
(tail -f "$W/note" > /dev/null 2>&1 &)
(sh -c 'tail -f /dev/null; :' preserve serve --socket-dir "$SHORT/s" > /dev/null 2>&1 &)
(sh -c 'tail -f /dev/null; :' preserve serve --socket-dir "$OTHER/s" > /dev/null 2>&1 &)
program_at "$T/persons/own/their-program"
undo_at "$W"
check "$NAME: the run's own processes end and its WORK and short directory go" \
  '[ "$RC" = 0 ] && [ ! -e "$W" ] && [ ! -e "$SHORT" ] && ! alive "^tail -f $W/note" && ! alive "preserve serve .*--socket-dir $SHORT/"'
check "$NAME: a daemon of another run's short directory and a program of the person's own survive it" \
  'alive "preserve serve .*--socket-dir $OTHER/" && alive "^$T/persons/own/their-program" && [ -e "$OTHER" ]'

if [ "$FAILS" = 0 ]; then echo "sftp-run-test: all as expected"; exit 0; fi
echo "sftp-run-test: $FAILS failed"
exit 1
