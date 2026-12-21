#!/bin/sh
# The flow of preserve-look-run.sh, with stand-ins for swift, the app, sample and log. It shows nothing of the app, of
# SwiftUI or of a Mac. It shows that the script builds once with the flag of the dump and no other, starts the app twice (as
# it starts, and against an empty socket directory) each time with the directory of its dump, asks one question per window,
# takes y, yes, n and no in any case and asks again for anything else, takes the sample and the log only for a window that is
# not drawn, ends with a RESULT line that names each window and the record's path, makes the tar of the dump, stops where
# there is no more input, refuses over an installed app that runs, an agent's session and what an earlier run left, and
# leaves nothing of its own. It shows too that the script reads the last text dump of each window run and puts into the RESULT
# line, per window, whether the split view is as high as the content of its window (preserves_window_content_has_the_windows_size,
# as far as a guest shows it): the dumps of the stand-in app are the two of the operator's run of 2026-12-17, reduced to the
# lines the reader needs (fixtures/), the one of a window that draws and the one of the blank window.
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
[ "$flag" = -DPRESERVE_LOOK ] || { echo "the look build has the flag of the dump and no other: '$flag'"; exit 1; }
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
echo "$PRESERVE_LOOK_DIR" >> "$STUBS/dumpdirs"
echo "preserve-app: arguments $*"
# What the look build writes: three dumps and a picture for the window.
mkdir -p "$PRESERVE_LOOK_DIR" && for m in 1-window-up 2-first-state 3-two-seconds-later; do echo dump > "$PRESERVE_LOOK_DIR/$m.txt"; echo png > "$PRESERVE_LOOK_DIR/$m-preserve.png"; done
# The last dump is the one of the operator's run that the test names for this window run (the directory's last part), if any.
f="$STUBS/dump-$(basename "$PRESERVE_LOOK_DIR")"
[ ! -f "$f" ] || cp "$f" "$PRESERVE_LOOK_DIR/3-two-seconds-later.txt"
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

# The dumps the stand-in app writes last: both windows of the connected run as the operator's run had them, and the one window
# of the run against no preserve.
FIX=$HERE/fixtures
use_dumps() { cp "$FIX/$1" "$T/stubs/dump-fixed"; cp "$FIX/$2" "$T/stubs/dump-notice-only"; }

RUN=$REPO/crates/p-ledge/mac/hand-test/preserve-look-run.sh
STATE=$HOME_DIR/procession-archives/hand-checks/preserve-look.state
# go: one run under limits of the kernel, the answers from $T/answers; RC, its output in $T/out.
go() {
  rm -f "$T/stubs/started" "$T/stubs/dumpdirs"
  (ulimit -t 60; ulimit -f 1000000
   env -u GC_SESSION_ID -u GC_SESSION_NAME HOME=$HOME_DIR STUBS=$T/stubs PATH="$T/stubs:$PATH" LOOK_RUN_TTY=$T/answers LOOK_RUN_BASE=$T/b \
     sh "$RUN" --any-os "$@") < /dev/null > "$T/out" 2>&1
  RC=$?
}
answers() { : > "$T/answers"; for a in "$@"; do echo "$a" >> "$T/answers"; done; }
nothing_left() { [ -z "$(ls "$T/b")" ] && [ ! -e "$STATE" ] && ! pgrep -f "$T/b/" > /dev/null; }
record() { tail -n 1 "$T/out"; }
result() { grep '^RESULT: ' "$T/out" | tail -n 1; }

# A window that draws: the dump of the run against no preserve stands in for both runs (no frozen copy in it).
use_dumps preserve-look-as-high-as-window.txt preserve-look-as-high-as-window.txt
answers '' y y y
go
check "all y: one build with the flag of the dump, the app started twice, the second time against an empty socket directory, the RESULT names the three windows and their layout, no sample" \
  '[ "$RC" = 0 ] && [ "$(wc -l < "$T/stubs/builds" | tr -d " ")" = 1 ] && [ "$(wc -l < "$T/stubs/started" | tr -d " ")" = 2 ] && [ -z "$(sed -n 1p "$T/stubs/started")" ] && sed -n 2p "$T/stubs/started" | grep -q -- "^--socket-dir .*/none$" && [ "$(result)" = "RESULT: fixed=y frozen=y layout-fixed=preserve=ok notice-only=y layout-notice-only=preserve=ok" ] && ! ls "$HOME_DIR"/procession-archives/hand-checks/preserve-look-2*-files/*/sample.txt > /dev/null 2>&1'
check "each start names a dump directory of its own inside the run's files, and the tar holds them" \
  'h=$HOME_DIR/procession-archives/hand-checks; f=$(ls -d "$h"/preserve-look-2*-files | tail -n 1); [ "$(sort -u "$T/stubs/dumpdirs" | wc -l | tr -d " ")" = 2 ] && [ -z "$(grep -v "^$f/" "$T/stubs/dumpdirs")" ] && tar -tf "$f.tar" | grep -q "fixed/1-window-up.txt" && tar -tf "$f.tar" | grep -q "notice-only/3-two-seconds-later.txt"'
check "the last lines name the tar and the record, and the record is the last line" \
  '[ "$(record)" = "$(ls -d "$HOME_DIR"/procession-archives/hand-checks/preserve-look-2*.log | tail -n 1)" ] && tail -n 2 "$T/out" | sed -n 1p | grep -q "files.tar$"'
check "it leaves nothing" nothing_left

# The blank window of the operator's run: the split view of each window is far higher than its window.
use_dumps preserve-look-higher-than-window.txt preserve-look-as-high-as-window.txt
answers '' n n y
go
check "preserves_window_content_has_the_windows_size: a dump whose split view is higher than its window is named in the RESULT and in the record with the view sizes; a dump whose split view is as high as its window is ok" \
  '[ "$RC" = 0 ] && [ "$(result)" = "RESULT: fixed=n frozen=n layout-fixed=preserve-frozen-copy=higher,preserve=higher notice-only=y layout-notice-only=preserve=ok" ] && grep -q "^layout (fixed): window preserve is higher than the window: content of the window 900x492, split view 900x2085, its platform host {{0, -770}, {900, 2085}}$" "$(record)" && grep -q "^layout (fixed): window preserve-frozen-copy is higher than the window: content of the window 800x500, split view 800x2032" "$(record)" && grep -q "^layout (notice-only): window preserve: the split view is 900x492, as high as the content of the window (900x492)$" "$(record)"'
check "it leaves nothing" nothing_left
use_dumps preserve-look-as-high-as-window.txt preserve-look-as-high-as-window.txt

answers '' maybe '' 'No, an empty window' YES 'y, only Setup shows content'
go
check "a word that is not yes or no is asked again, in any case and with a note after it, and the answers stand in the record" \
  '[ "$RC" = 0 ] && [ "$(grep -o "That is not yes or no" "$T/out" | wc -l | tr -d " ")" = 2 ] && [ "$(result)" = "RESULT: fixed=n frozen=y layout-fixed=preserve=ok notice-only=y layout-notice-only=preserve=ok" ] && grep -q "^answered (fixed preserve): No, an empty window" "$(record)" && grep -q "^answered (notice-only preserve): y, only Setup shows content" "$(record)"'
check "a sample and a log for the window that was not drawn only, and what the app printed for each" \
  'f=$(ls -d "$HOME_DIR"/procession-archives/hand-checks/preserve-look-2*-files | tail -n 1); [ -f "$f/fixed/sample.txt" ] && [ -f "$f/fixed/log.txt" ] && [ ! -e "$f/notice-only/sample.txt" ] && [ -f "$f/notice-only/app-out.txt" ] && grep -q "arguments --socket-dir" "$f/notice-only/app-out.txt"'
check "it leaves nothing" nothing_left

answers '' nope no no n
go
check "all n: the RESULT says so and the notice-only window has its sample too" \
  '[ "$RC" = 0 ] && [ "$(result)" = "RESULT: fixed=n frozen=n layout-fixed=preserve=ok notice-only=n layout-notice-only=preserve=ok" ] && [ -f "$(ls -d "$HOME_DIR"/procession-archives/hand-checks/preserve-look-2*-files | tail -n 1)/notice-only/sample.txt" ] && nothing_left'

answers '' y
go
check "no more input where a question waits: the run stops with what it has and leaves nothing" \
  '[ "$RC" = 1 ] && grep -q "^STOP: no answer at the terminal" "$T/out" && grep -q "^RESULT: no look was made" "$T/out" && nothing_left'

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
