#!/bin/sh
# The flow of preserve-look-run.sh, with stand-ins for swift, the app, sample and log. It shows nothing of the app, of
# SwiftUI or of a Mac. It shows that the script builds once with no flag of the window, starts the app once and asks one
# question, ends there where the answer is y, opens the app once more against an empty socket directory where it is not,
# takes the sample and the log only after an answer that is not y, ends with a RESULT line that names each look and the
# record's path, refuses over an installed app that runs, an agent's session and what an earlier run left, and leaves
# nothing of its own.
#   sh crates/p-ledge/mac/hand-test/tests/preserve-look-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/plt.XXXXXX") || exit 2
trap 'pkill -f "${T:?}/" 2> /dev/null; rm -rf "${T:?}"' EXIT
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 30 "$T/out" 2> /dev/null | sed 's/^/    | /'; fi; }

# A checkout with the script, the real bundle.sh, icon.sh and Info.plist.
REPO=$T/repo
mkdir -p "$REPO/crates/p-ledge/mac/hand-test" "$REPO/mac/apps/bundle" "$REPO/mac/apps/icons" "$T/stubs" "$T/b"
cp "$HERE/../preserve-look-run.sh" "$REPO/crates/p-ledge/mac/hand-test/"
cp "$ROOT/mac/apps/bundle.sh" "$ROOT/mac/apps/icon.sh" "$REPO/mac/apps/"
cp "$ROOT/mac/apps/icons/preserve.svg" "$ROOT/mac/apps/icons/render.swift" "$REPO/mac/apps/icons/"
cp "$ROOT/mac/apps/bundle/preserve.plist" "$REPO/mac/apps/bundle/"
( cd "$REPO" && git init -q . && git config user.email t@example.org && git config user.name t && git add -A && git commit -q -m one ) || exit 2

# The home: the socket of a preserve serve that nothing answers on, which is all the script looks at.
HOME_DIR=$T/home
mkdir -p "$HOME_DIR/Library/Application Support/p-reserve"
SOCKET="$HOME_DIR/Library/Application Support/p-reserve/p-reserve.sock"
perl -MIO::Socket::UNIX -e '
  $s = IO::Socket::UNIX->new(Local => $ARGV[0], Listen => 1) or die "socket: $!";
  sleep 600' "$SOCKET" &
await "the stand-in socket" test -S "$SOCKET" || exit 2

stub() { cat > "$T/stubs/$1"; chmod 755 "$T/stubs/$1"; }
stub sleep <<'S'
#!/bin/sh
exec /bin/sleep 0.2
S
stub swift <<'S'
#!/bin/sh
[ "$1" = --version ] && { echo "Swift version 0.0 (stand-in)"; exit 0; }
# The icon's drawing, which icon.sh runs: the ten files of an iconset.
case "$1" in */render.swift) for n in 16x16 16x16@2x 32x32 32x32@2x 128x128 128x128@2x 256x256 256x256@2x 512x512 512x512@2x; do echo png > "$3/icon_$n.png"; done; exit 0 ;; esac
show=0 flag=''
while [ "$#" -gt 0 ]; do case "$1" in --scratch-path) out=$2/release; shift ;; --show-bin-path) show=1 ;; -Xswiftc) flag=$2; shift ;; esac; shift; done
[ "$show" = 0 ] || { echo "$out"; exit 0; }
echo x >> "$STUBS/builds"
if [ -e "$STUBS/red" ]; then echo "$STUBS/mac/apps/Sources/PreserveApp/PreserveApp.swift:3:1: error: stand-in"; exit 1; fi
[ -z "$flag" ] || { echo "a build flag the release build has not: $flag"; exit 1; }
mkdir -p "$out" && cp "$STUBS/preserve-app" "$out/"
S
# iconutil packs the iconset into the one file.
stub iconutil <<'S'
#!/bin/sh
[ "$1 $2" = "-c icns" ] && [ "$3" = -o ] && [ -d "$5" ] || exit 2
echo icns > "$4"
S
# The app: notes the arguments it was started with, and runs until it is ended.
stub preserve-app <<'S'
#!/bin/sh
echo "$*" >> "$STUBS/started"
echo "preserve-app: arguments $*"
exec /bin/sleep 600
S
stub sample <<'S'
#!/bin/sh
# sample PID SECONDS -file FILE
echo "sample of $1" > "$4"
S
stub log <<'S'
#!/bin/sh
echo "log: $*"
S
stub pgrep <<S
#!/bin/sh
case "\$*" in *preserve.app/Contents/MacOS/preserve-app*) [ -e "\$STUBS/installed-running" ]; exit ;; esac
exec $(command -v pgrep) "\$@"
S

RUN=$REPO/crates/p-ledge/mac/hand-test/preserve-look-run.sh
STATE=$HOME_DIR/procession-archives/hand-checks/preserve-look.state
# go: one run under limits of the kernel, the answers from $T/answers; RC, its output in $T/out.
go() {
  rm -f "$T/stubs/started"
  (ulimit -t 60; ulimit -f 1000000
   env -u GC_SESSION_ID -u GC_SESSION_NAME HOME=$HOME_DIR STUBS=$T/stubs PATH="$T/stubs:$PATH" LOOK_RUN_TTY=$T/answers LOOK_RUN_BASE=$T/b \
     sh "$RUN" --any-os "$@") < /dev/null > "$T/out" 2>&1
  RC=$?
}
answers() { : > "$T/answers"; for a in "$@"; do echo "$a" >> "$T/answers"; done; }
nothing_left() { [ -z "$(ls "$T/b")" ] && [ ! -e "$STATE" ] && ! pgrep -f "$T/b/" > /dev/null; }
record() { tail -n 1 "$T/out"; }
result() { grep '^RESULT: ' "$T/out" | tail -n 1; }

answers '' y
go
check "a look that is y: one build, the app started once with no argument, no second look, no sample" \
  '[ "$RC" = 0 ] && [ "$(wc -l < "$T/stubs/builds")" = 1 ] && [ "$(wc -l < "$T/stubs/started")" = 1 ] && [ -z "$(cat "$T/stubs/started")" ] && [ "$(result)" = "RESULT: fixed=y" ] && [ ! -e "$HOME_DIR/procession-archives/hand-checks/preserve-look-fixed-sample.txt" ]'
check "the record is the last line" '[ "$(record)" = "$(ls -d "$HOME_DIR"/procession-archives/hand-checks/preserve-look-2*.log | tail -n 1)" ]'
check "it leaves nothing" nothing_left

answers '' 'n an empty window' y
go
check "a look that is n: the app once more against an empty socket directory, and the RESULT names both" \
  '[ "$RC" = 0 ] && [ "$(wc -l < "$T/stubs/started")" = 2 ] && sed -n 2p "$T/stubs/started" | grep -q -- "^--socket-dir .*/none$" && [ "$(result)" = "RESULT: fixed=n notice-only=y" ] && grep -q "^answered: n an empty window" "$(record)"'
check "a sample and a log for the look that was not drawn only, and what the app printed for each" \
  'h=$HOME_DIR/procession-archives/hand-checks; [ -f "$h/preserve-look-fixed-sample.txt" ] && [ -f "$h/preserve-look-fixed-log.txt" ] && [ ! -e "$h/preserve-look-notice-only-sample.txt" ] && [ -f "$h/preserve-look-notice-only-out.txt" ] && grep -q "arguments --socket-dir" "$h/preserve-look-notice-only-out.txt"'
check "it leaves nothing" nothing_left

answers '' n n
go
check "both n: the RESULT says so and both have their sample" \
  '[ "$RC" = 0 ] && [ "$(result)" = "RESULT: fixed=n notice-only=n" ] && [ -f "$HOME_DIR/procession-archives/hand-checks/preserve-look-notice-only-sample.txt" ] && nothing_left'

: > "$T/stubs/red"
answers ''
go
check "a build that fails stops with the compiler's line and no look" \
  '[ "$RC" = 1 ] && grep -q "^  .*PreserveApp.swift:3:1: error: stand-in" "$T/out" && [ ! -e "$T/stubs/started" ] && grep -q "^RESULT: no look was made" "$T/out" && nothing_left'
rm "$T/stubs/red"

: > "$T/stubs/installed-running"
go
check "the installed app runs: refused, nothing started" '[ "$RC" = 2 ] && grep -q "preserve.s app is running" "$T/out" && nothing_left'
rm "$T/stubs/installed-running"

( env HOME=$HOME_DIR GC_SESSION_ID=x STUBS=$T/stubs PATH="$T/stubs:$PATH" LOOK_RUN_TTY=$T/answers LOOK_RUN_BASE=$T/b sh "$RUN" --any-os ) < /dev/null > "$T/out" 2>&1
RC=$?
check "an agent's session: refused" '[ "$RC" = 2 ] && grep -q "an agent.s session" "$T/out" && nothing_left'

mkdir "$T/b/pl.abc123"
mkdir -p "$(dirname "$STATE")" && printf 'R=%s\n' "$T/b/pl.abc123" > "$STATE"
go
check "over what is left: refused, and --undo removes it" '[ "$RC" = 2 ] && grep -q -- "--undo" "$T/out" && [ -d "$T/b/pl.abc123" ]'
go --undo
check "--undo takes it away" '[ "$RC" = 0 ] && nothing_left'
printf 'R=%s\n' "$T/home" > "$STATE"
go --undo
check "--undo removes no directory it did not make" '[ "$RC" = 1 ] && [ -d "$T/home" ]'
rm -f "$STATE"

if [ "$FAILS" = 0 ]; then echo "preserve-look-run-test: all as expected"; exit 0; fi
echo "preserve-look-run-test: $FAILS failed"
exit 1
