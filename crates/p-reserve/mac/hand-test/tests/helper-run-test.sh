#!/bin/sh
# The end of helper-run.sh, against stand-ins for the helper's drive tool, preserve and the tools of macOS. It runs on
# Linux. It shows nothing of the helper, of a signature or of macOS, and judges none of the checks H1 to H10: the stand-ins
# do not model them. It shows one thing:
#   hand_copy_under_preserves_identifier_is_removed_at_every_end: however the run ends (by itself, at a stop, by INT, TERM
#   or HUP), the copies it signed are gone and nothing runs from them.
#   sh crates/p-reserve/mac/hand-test/tests/helper-run-test.sh
set -u
LC_ALL=C
export LC_ALL
unset CDPATH

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
HAND=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/helper-run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
trap 'pkill -9 -f "$T/" 2> /dev/null; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that no stand-in outlives a test that was interrupted.
trap 'exit 1' HUP INT TERM
# The person's home is nothing the script under test or the test's own git may read: they get one of the test's.
mkdir "$T/home" || exit 2
HOME=$T/home
export HOME

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 15 "$T/out" | sed 's/^/  | /'; fi; }

REPO=$T/repo/crates/p-reserve STUBS=$T/stubs SYS=$T/sys
export STUBS
# The program a stand-in links to, found once, before the stand-ins are first on PATH.
SLEEP=$(command -v sleep) || exit 2
export SLEEP
mkdir -p "$REPO/mac/hand-test" "$REPO/examples" "$STUBS/bin" "$T/tmp" "$SYS/usr/local/libexec/preserve" \
  "$SYS/Library/LaunchDaemons" "$SYS/usr/local/bin" || exit 2
cp "$HAND/helper-run.sh" "$REPO/mac/hand-test/"
: > "$REPO/examples/helper-drive.rs"
: > "$SYS/usr/local/libexec/preserve/preserve-helper"
: > "$SYS/Library/LaunchDaemons/de.c-it-work.procession.preserve.helper.plist"
: > "$SYS/usr/local/bin/preserve"
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
W=$T/tmp/preserve-helper-hand-test

# seen: which copies are there now. send SIGNAL: to the script under test, and to the caller as a terminal would.
cat > "$STUBS/lib.sh" <<'STUB'
seen() { ls "$TMPDIR/preserve-helper-hand-test/bin" > "$STUBS/copies-then"; }
send() { kill -"$1" "$(cat "$STUBS/script.pid")"; kill -"$1" $$; }
STUB
tool() { cat > "$STUBS/bin/$1"; chmod 755 "$STUBS/bin/$1"; }
# The drive tool: without "$STUBS/hold" a hold is refused, which stops the run; with it a hold stays until it is ended.
cat > "$STUBS/drive" <<'STUB'
#!/bin/sh
. "$STUBS/lib.sh"
case ${0##*/}:$2 in
  drive-preserve:status) echo "status answered" ;;
  drive-preserve:take) echo "take ok" ;;
  drive-preserve:hold)
    if [ ! -e "$STUBS/hold" ]; then seen; echo "hold refused"; exit 3; fi
    echo "hold ok hold=1 path=$STUBS/nowhere"
    # It stays as a program whose command line starts with the run's bin directory, as a copy of the run's has it on a Mac: a
    # link to sleep there (a link, not a copy: a Mac ends a copy of one of its programs, and cp of a link copies the program),
    # which the run's removal of that directory takes away.
    bin=$TMPDIR/preserve-helper-hand-test/bin
    ln -s "$SLEEP" "$bin/stay-$$" && exec "$bin/stay-$$" 600 ;;
  *) echo "not answered"; exit 3 ;;
esac
STUB
# preserve: its daemon listens until it is ended, and answers nobody. Its command line starts with its path, as a program's
# does on a Mac (a script's would start with the interpreter).
cat > "$STUBS/preserve" <<'STUB'
#!/usr/bin/perl
use strict; use warnings; use IO::Socket::UNIX;
$0 = join(" ", $0, @ARGV);
exit 3 unless @ARGV && $ARGV[0] eq "serve";
my ($dir) = grep { $ARGV[$_ - 1] eq "--socket-dir" } 1 .. $#ARGV;
mkdir $ARGV[$dir];
alarm 600; # a copy left running must outlast the hang guard, or it would pass for one that was ended
my $s = IO::Socket::UNIX->new(Local => "$ARGV[$dir]/p-reserve.sock", Listen => 4) or die "$!\n";
while (my $c = $s->accept) { close $c }
STUB
tool cargo <<'STUB'
#!/bin/sh
mkdir -p "$CARGO_TARGET_DIR/debug/examples" && cp "$STUBS/drive" "$CARGO_TARGET_DIR/debug/examples/helper-drive" \
  && cp "$STUBS/preserve" "$CARGO_TARGET_DIR/debug/preserve" \
  && chmod 755 "$CARGO_TARGET_DIR/debug/examples/helper-drive" "$CARGO_TARGET_DIR/debug/preserve"
STUB
tool codesign <<'STUB'
#!/bin/sh
case " $* " in
  *" --display "*)
    echo "Identifier=de.c-it-work.procession.preserve.helper"
    echo "TeamIdentifier=ABCDE12345"
    echo "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1" ;;
esac
STUB
# sudo: as nobody lists the held mount, "$STUBS/signal" is sent. Where the run kills the helper, the second hold ends.
tool sudo <<'STUB'
#!/bin/sh
. "$STUBS/lib.sh"
case "$*" in
  "-u nobody ls "*) if [ -e "$STUBS/signal" ]; then seen; send "$(cat "$STUBS/signal")"; fi ;;
  "pkill "*) : > "$STUBS/pkill-called"; seen; kill "$(cat "$TMPDIR/preserve-helper-hand-test/hold2.pid")" ;;
esac
exit 0
STUB
tool tmutil <<'STUB'
#!/bin/sh
[ "$1" != localsnapshot ] || echo "Created local snapshot with date: 2026-01-02-030405"
STUB
tool uname <<'STUB'
#!/bin/sh
echo Darwin
STUB
printf '#!/bin/sh\nexit 0\n' > "$STUBS/bin/sw_vers"; chmod 755 "$STUBS/bin/sw_vers"
# mount: the helper's run directory holds a mount of another program where "$STUBS/foreign-hold" is.
tool mount <<'STUB'
#!/bin/sh
[ ! -e "$STUBS/foreign-hold" ] || echo "/dev/disk3s5 on /private/var/run/de.c-it-work.procession.preserve.helper/501/hold-of-another (apfs, local, read-only, nobrowse)"
exit 0
STUB
PATH=$STUBS/bin:$PATH
export PATH

# go: one run under limits of the kernel, in the foreground so that INT reaches it; RC, its output in $T/out.
go() {
  rm -f "$STUBS/copies-then" "$STUBS/script.pid" "$STUBS/pkill-called"
  (ulimit -t 60; ulimit -f 20000
   HELPER_TEST_ROOT=$SYS TMPDIR=$T/tmp sh -c 'echo $$ > "$STUBS/script.pid"; exec sh "$@"' sh "$REPO/mac/hand-test/helper-run.sh" \
     --commit "$COMMIT" --team ABCDE12345 --identity 0000000000000000000000000000000000000000 --log "$T/log") \
    < /dev/null > "$T/out" 2>&1
  RC=$?
}
undo() {
  (ulimit -t 60; ulimit -f 20000; TMPDIR=$T/tmp sh "$REPO/mac/hand-test/helper-run.sh" --undo --log "$T/log") > "$T/out" 2>&1
  RC=$?
}
# undo_at DIR: --undo with a --work of its own.
undo_at() {
  (ulimit -t 60; ulimit -f 20000; TMPDIR=$T/tmp sh "$REPO/mac/hand-test/helper-run.sh" --undo --work "$1" --log "$T/log") > "$T/out" 2>&1
  RC=$?
}
said() { grep -qF -- "$1" "$T/out"; }
# A program that runs, under that path, as a run's copy does: a link to sleep, so that the command line starts with the path
# (a link, not a copy: a Mac ends a copy of one of its programs at its start). It ends by itself after 600 s; the trap at the
# top ends every such process under this test's directory at every exit.
program_at() {
  mkdir -p "$(dirname "$1")" && { [ -e "$1" ] || ln -s "$(command -v sleep)" "$1"; } && ("$1" 600 > /dev/null 2>&1 &)
}
alive() { pgrep -f "^$1" > /dev/null 2>&1; }
# The two copies under preserve's identifier were there while the run was under way.
were_there() { grep -qx preserve "$STUBS/copies-then" && grep -qx drive-preserve "$STUBS/copies-then"; }
# The hang guard, in seconds. The script does not wait for what it kills: that is gone in a moment, and one that stays is
# a failure whatever the guard's length.
HANG_GUARD=120
no_copy_left() {
  [ ! -e "$W/bin" ] || return 1
  looks=0
  while pgrep -f "$W/bin/" > /dev/null 2>&1; do
    [ "$looks" -lt $((10 * HANG_GUARD)) ] || return 1
    sleep 0.1; looks=$((looks + 1))
  done
}
NAME=hand_copy_under_preserves_identifier_is_removed_at_every_end

go
check "$NAME: a stop" '[ "$RC" = 1 ] && said "STOP: no hold" && were_there && no_copy_left'
check "the rest stays for --undo" '[ -f "$W/.made-by-helper-run" ]'
undo
check "--undo removes it" '[ "$RC" = 0 ] && [ ! -e "$W" ]'

: > "$STUBS/hold"
for signal in INT TERM HUP; do
  echo "$signal" > "$STUBS/signal"
  go
  check "$NAME: $signal, with a hold running from a copy" '[ "$RC" = 1 ] && ! said "to see  H7" && were_there && no_copy_left'
  undo
  check "--undo after $signal" '[ "$RC" = 0 ] && [ ! -e "$W" ]'
done

rm "$STUBS/signal"
go
check "$NAME: a run that goes to its end" '[ "$RC" = 1 ] && said "a check differed; the log is" && were_there && no_copy_left && [ -e "$STUBS/pkill-called" ]'
undo
check "--undo after the end" '[ "$RC" = 0 ] && [ ! -e "$W" ]'


# --undo ends and removes only what the run made: nothing under a --work that the script did not make, and of a --work that it
# made only the programs that start from its bin directory.
NAME=a_hand_run_ends_and_removes_only_what_it_made
FOREIGN=$T/persons/preserve-helper-hand-test
program_at "$FOREIGN/bin/their-program"
undo_at "$FOREIGN"
check "$NAME: a --work that the script did not make is left alone, and what runs under it with it" \
  '[ "$RC" = 1 ] && said "was not made by this script" && alive "$FOREIGN/bin/their-program" && [ -e "$FOREIGN/bin/their-program" ]'
rm -rf "${FOREIGN:?}.gone"
pkill -9 -f "^$FOREIGN/" 2> /dev/null

mkdir -p "$W/bin"
: > "$W/.made-by-helper-run"
program_at "$W/bin/drive-preserve"
echo note > "$W/note"
(tail -f "$W/note" > /dev/null 2>&1 &)
undo
check "$NAME: --undo ends the program that starts from the run's bin directory and removes WORK" \
  '[ "$RC" = 0 ] && [ ! -e "$W" ] && ! alive "$W/bin/"'
check "$NAME: a process that only names WORK in an argument is not the run's and stays" 'pgrep -f "^tail -f $W/note" > /dev/null'
pkill -f "^tail -f $W/note" 2> /dev/null

# The helper's own holds of another program stay: a kill of the helper (H7) is refused while one is mounted.
touch "$STUBS/foreign-hold"
go
check "$NAME: a hold of the installed helper that the run did not make stops the run before the helper is killed" \
  '[ "$RC" = 1 ] && said "STOP: the installed helper holds a snapshot that this run did not make" && [ ! -e "$STUBS/pkill-called" ] && no_copy_left'
undo
rm -f "$STUBS/foreign-hold"
if [ "$FAILS" = 0 ]; then echo "helper-run-test: all as expected"; exit 0; fi
echo "helper-run-test: $FAILS failed"
exit 1
