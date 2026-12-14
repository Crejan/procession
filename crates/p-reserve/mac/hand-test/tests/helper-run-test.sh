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
T=$(mktemp -d "${TMPDIR:-/tmp}/helper-run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
trap 'pkill -9 -f "$T/" 2> /dev/null; rm -rf "${T:?}"' EXIT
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
    while [ -d "$STUBS" ]; do sleep 1; done ;;
  *) echo "not answered"; exit 3 ;;
esac
STUB
# preserve: its daemon listens until it is ended, and answers nobody.
cat > "$STUBS/preserve" <<'STUB'
#!/usr/bin/perl
use strict; use warnings; use IO::Socket::UNIX;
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
  "pkill "*) seen; kill "$(cat "$TMPDIR/preserve-helper-hand-test/hold2.pid")" ;;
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
for name in sw_vers mount; do printf '#!/bin/sh\nexit 0\n' > "$STUBS/bin/$name"; chmod 755 "$STUBS/bin/$name"; done
PATH=$STUBS/bin:$PATH
export PATH

# go: one run under limits of the kernel, in the foreground so that INT reaches it; RC, its output in $T/out.
go() {
  rm -f "$STUBS/copies-then" "$STUBS/script.pid"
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
said() { grep -qF -- "$1" "$T/out"; }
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
check "$NAME: a run that goes to its end" '[ "$RC" = 1 ] && said "a check differed; the log is" && were_there && no_copy_left'
undo
check "--undo after the end" '[ "$RC" = 0 ] && [ ! -e "$W" ]'

if [ "$FAILS" = 0 ]; then echo "helper-run-test: all as expected"; exit 0; fi
echo "helper-run-test: $FAILS failed"
exit 1
