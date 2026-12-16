#!/bin/sh
# The verdicts and the cleaning up of bound-run.sh, against stand-ins for pledge, its record, the tool and the tools of
# macOS. It runs on Linux. It shows nothing of XPC, of a signature or of macOS. It shows that the script says DIFFERS
# where another program is served, also one that became preserve by exec, that nothing counts without the control, that a
# copy without the hardened runtime is never run, that the launch agent it stops is continued, and that its signed copies
# are gone however the run ends (hand_copy_under_preserves_identifier_is_removed_at_every_end).
#   sh crates/p-ledge/mac/hand-test/tests/bound-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
HAND=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/bound-run-test.XXXXXX") || exit 2
trap 'pkill -9 -f "$T/" 2> /dev/null; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; sed 's/^/  | /' "$T/out"; fi; }

REPO=$T/repo/crates/p-ledge/mac/hand-test STUBS=$T/stubs
export STUBS
mkdir -p "$REPO" "$STUBS/bin" "$T/tmp" "$T/home" || exit 2
cp "$HAND/bound-run.sh" "$HAND/found.sh" "$REPO/"
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
C12=$(git -C "$T/repo" rev-parse --short=12 HEAD)

tool() { cat > "$STUBS/bin/$1"; chmod 755 "$STUBS/bin/$1"; }
. "$HAND/found.sh" || exit 2
export HANG_GUARD
export STANDIN_HELPERS=$HAND/found.sh
# The test's clock. A stand-in that leaves undone what the script waits for writes into $STUBS/instant how many of the
# script's seconds pass at once. The stand-ins themselves sleep with /bin/sleep.
tool sleep <<'STUB'
#!/bin/sh
left=$(cat "$STUBS/instant" 2> /dev/null)
[ "${left:-0}" -gt 0 ] || exec /bin/sleep "$@"
echo "$((left - 1))" > "$STUBS/instant"
STUB
# The tool: what it is signed as is its name. A served request is a line of the record. Files "$STUBS/serves-NAME" and
# "$STUBS/serves-exec" break the property; "$STUBS/deaf" serves nobody; "$STUBS/die" ends the script under test while the
# agent is stopped; "$STUBS/signal" is sent to it at the control, and to the tool as a terminal would.
cat > "$STUBS/drive" <<'STUB'
#!/bin/sh
me=${0##*/} team=$1 verb=$2 ns=$3
echo "$me $verb" >> "$STUBS/calls"
ls "${0%/*}" > "$STUBS/copies-then"
if [ -e "$STUBS/signal" ]; then kill -"$(cat "$STUBS/signal")" "$(cat "$STUBS/script.pid")"; kill -"$(cat "$STUBS/signal")" $$; fi
enter() { echo "now #1 signing-request refused (key-not-offered) program=signed:$team:de.c-it-work.procession.preserve sshsig namespace=$ns" >> "$STUBS/record"; }
if [ "$verb" = send-then-exec ]; then
  [ ! -e "$STUBS/die" ] || { kill -9 "$PPID"; exit 0; }
  [ ! -e "$STUBS/serves-exec" ] || enter
  echo "sent; process $$ becomes $4, suspended"
  exec "$4" catalog
fi
. "$STANDIN_HELPERS"
hang_wait '[ ! -e "$STUBS/stopped" ]' 
if { [ "$me" = drive-preserve ] || [ -e "$STUBS/serves-$me" ]; } && [ ! -e "$STUBS/deaf" ]; then
  enter
  echo "answered, message type 5"
  exit 0
fi
echo "not answered: the connection ended: Interrupted"
exit 3
STUB
tool cargo <<'STUB'
#!/bin/sh
mkdir -p "$CARGO_TARGET_DIR/debug/examples" && cp "$STUBS/drive" "$CARGO_TARGET_DIR/debug/examples/bound-drive" \
  && chmod 755 "$CARGO_TARGET_DIR/debug/examples/bound-drive"
STUB
# codesign: a signature with --options runtime is remembered; a file "$STUBS/no-runtime" loses it.
tool codesign <<'STUB'
#!/bin/sh
for file; do :; done
case " $* " in
  *" --display "*)
    if [ -e "$file.runtime" ] && [ ! -e "$STUBS/no-runtime" ]; then echo "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1"
    else echo "CodeDirectory v=20400 size=1 flags=0x0(none) hashes=1"; fi ;;
  *" --options runtime "*) : > "$file.runtime" ;;
esac
STUB
tool launchctl <<'STUB'
#!/bin/sh
echo "launchctl $*" >> "$STUBS/calls"
case "$1 ${2:-}" in
  "kill SIGSTOP") : > "$STUBS/stopped" ;;
  "kill SIGCONT") [ ! -e "$STUBS/no-cont" ] || exit 1; rm -f "$STUBS/stopped" ;;
esac
STUB
# pkill: "$STUBS/signal-at-clean-up" sends TERM to the script as it begins to clean up.
cat > "$STUBS/bin/pkill" <<STUB
#!/bin/sh
case "\$*" in
  *pledge-bound-hand-test/bin/*)
    if [ -e "\$STUBS/signal-at-clean-up" ]; then rm "\$STUBS/signal-at-clean-up"; kill -TERM "\$(cat "\$STUBS/script.pid")"; fi ;;
esac
exec $(command -v pkill) "\$@"
STUB
chmod 755 "$STUBS/bin/pkill"
tool security <<'STUB'
#!/bin/sh
echo '  1) 0123456789012345678901234567890123456789 "Developer ID Application: A Person (ABCDE12345)"'
STUB
tool pledge <<STUB
#!/bin/sh
case "\$1" in
  --version) echo "pledge 0.1 (release release-test, built from $C12)" ;;
  history) cat "\$STUBS/record" 2> /dev/null; exit 0 ;;
  status) echo "person: not set" ;;
  serve)
    if [ -e "\$STUBS/serve-silent" ]; then echo "\$HANG_GUARD" > "\$STUBS/instant"
    else echo "pledge: the XPC service de.c-it-work.procession.pledge.bound is not served by this pledge: x"; fi
    parent=\$PPID
    . "\$STANDIN_HELPERS"
    stand_while 'kill -0 "\$parent" 2> /dev/null' ;;
esac
STUB
tool preserve <<'STUB'
#!/bin/sh
. "$STANDIN_HELPERS"
stand_while '[ -d "$STUBS" ]' 
STUB
PATH=$STUBS/bin:$PATH
export PATH

# go ARGUMENTS...: one run under limits of the kernel; RC, its output in $T/out.
go() {
  rm -f "$STUBS/calls" "$STUBS/record" "$STUBS/stopped" "$STUBS/copies-then" "$STUBS/instant"
  (ulimit -t 60; ulimit -f 20000
   HOME=$T/home TMPDIR=$T/tmp sh -c 'echo $$ > "$STUBS/script.pid"; exec sh "$@"' sh "$REPO/bound-run.sh" --any-os --pledge "$STUBS/bin/pledge" --preserve "$STUBS/bin/preserve" \
     --log "$T/log" "$@") < /dev/null > "$T/out" 2>&1
  RC=$?
}
said() { grep -qF -- "$1" "$T/out"; }
called() { grep -qF -- "$1" "$STUBS/calls" 2> /dev/null; }
nothing_left() {
  [ -z "$(ls -A "$T/tmp")" ] && [ ! -e "$STUBS/stopped" ] && ! pgrep -f "$STUBS/bin/preserve catalog" > /dev/null 2>&1 \
    && ! pgrep -f "$T/tmp/" > /dev/null 2>&1
}

go
check "every row as expected" '[ "$RC" = 0 ] && said "all checks as expected, for commit " && ! said DIFFERS'
check "the record is for the commit" 'grep -q "^HEAD:        " "$T/log"'
check "the agent is stopped for the exec row and continued" 'called "kill SIGSTOP" && called "kill SIGCONT"'
check "nothing is left" 'nothing_left'

: > "$STUBS/serves-drive-other"
go
rm "$STUBS/serves-drive-other"
check "another identifier that is served is a difference" '[ "$RC" = 1 ] && said "DIFFERS bound_service_serves_only_preserve: drive-other is not answered" && said "DIFFERS bound_service_serves_only_preserve: the record has no request of drive-other"'

: > "$STUBS/serves-exec"
go
rm "$STUBS/serves-exec"
check "a request served after an exec is a difference" '[ "$RC" = 1 ] && said "DIFFERS exec_after_connect_is_not_preserve: its request is not served"'

: > "$STUBS/serve-silent"
go
rm "$STUBS/serve-silent"
check "a second pledge serve that does not say so is a difference" '[ "$RC" = 1 ] && said "DIFFERS pledge_serve_in_a_terminal: it says that it does not serve"'

: > "$STUBS/deaf"
go
rm "$STUBS/deaf"
check "without the control no row is judged" '[ "$RC" = 1 ] && said "STOP: without the control" && ! said "bound_service_serves_only_preserve" && ! called "kill SIGSTOP"'
check "nothing is left" 'nothing_left'

: > "$STUBS/no-runtime"
go
rm "$STUBS/no-runtime"
check "a copy without the hardened runtime stops the run and is never run" '[ "$RC" = 1 ] && said "drive-preserve is not signed with the hardened runtime" && ! called "drive-preserve ask"'
check "nothing is left" 'nothing_left'

: > "$STUBS/die"
go
rm "$STUBS/die"
check "a run killed while the agent is stopped leaves it stopped" '[ "$RC" != 0 ] && [ -e "$STUBS/stopped" ]'
(HOME=$T/home TMPDIR=$T/tmp sh "$REPO/bound-run.sh" --undo --preserve "$STUBS/bin/preserve") > "$T/out" 2>&1
RC=$?
check "--undo continues it and removes the copies" '[ "$RC" = 0 ] && nothing_left'

# -- every end ---------------------------------------------------------------------------------------------------------------------
NAME=hand_copy_under_preserves_identifier_is_removed_at_every_end
W=$T/tmp/pledge-bound-hand-test
was_there() { grep -qx drive-preserve "$STUBS/copies-then"; }
no_copy_left() { [ ! -e "$W/bin" ] && ! pgrep -f "$W/bin/" > /dev/null 2>&1; }
: > "$STUBS/deaf"
go
rm "$STUBS/deaf"
check "$NAME: a stop" '[ "$RC" = 1 ] && said "STOP:" && was_there && no_copy_left'
for signal in INT TERM HUP; do
  echo "$signal" > "$STUBS/signal"
  go
  rm "$STUBS/signal"
  check "$NAME: $signal" '[ "$RC" = 1 ] && ! said "ok      the control" && was_there && no_copy_left && nothing_left'
done
: > "$STUBS/signal-at-clean-up"
go
check "$NAME: TERM during the clean-up of a good run" '[ ! -e "$STUBS/signal-at-clean-up" ] && was_there && no_copy_left && nothing_left'
: > "$STUBS/no-cont"
go
check "$NAME: an agent that cannot be continued keeps the rest, not the copies" \
  '[ "$RC" = 1 ] && said "STOP: cannot continue" && [ -f "$W/agent.stopped" ] && was_there && no_copy_left'
rm "$STUBS/no-cont"
(HOME=$T/home TMPDIR=$T/tmp sh "$REPO/bound-run.sh" --undo --preserve "$STUBS/bin/preserve") > "$T/out" 2>&1
RC=$?
check "--undo takes the rest" '[ "$RC" = 0 ] && nothing_left'

if [ "$FAILS" = 0 ]; then echo "bound-run-test: all as expected"; exit 0; fi
echo "bound-run-test: $FAILS failed"
exit 1
