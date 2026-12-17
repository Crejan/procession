#!/bin/sh
# The flow of app-run.sh, against a real pledge of this checkout (development form, on any system) and stand-ins for swift,
# cargo, the app and the clipboard. The stand-in app does through pledge's command line what a press in the app asks for,
# when the script says what to press. It shows nothing of the app, of SwiftUI or of a Mac. It shows that the script reads
# pledge's questions and state as pledge writes them, answers a question only after it looked, says where what the app did
# differs, keeps the clipboard out of the record, runs the steps of each part, refuses over what is left and takes away
# what it made. Build pledge first: cargo build -p p-ledge --bin pledge (the sweep has it from its workspace build).
#   sh crates/p-ledge/mac/hand-test/tests/app-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
PLEDGE=${CARGO_TARGET_DIR:-$ROOT/target}/debug/pledge
case "$PLEDGE" in /*) ;; *) PLEDGE=$ROOT/$PLEDGE ;; esac
[ -x "$PLEDGE" ] || { echo "STOP: $PLEDGE is not built: cargo build -p p-ledge --bin pledge"; exit 2; }
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/art.XXXXXX") || exit 2
trap 'pkill -f "${T:?}/" 2> /dev/null; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 30 "$T/out" 2> /dev/null | sed 's/^/    | /'; fi; }

# A checkout with the script and the real bundle.sh, icon.sh and Info.plist.
REPO=$T/repo
mkdir -p "$REPO/crates/p-ledge/mac/hand-test" "$REPO/mac/apps/bundle" "$REPO/mac/apps/icons" "$T/home" "$T/stubs" "$T/b"
cp "$HERE/../app-run.sh" "$HERE/../found.sh" "$REPO/crates/p-ledge/mac/hand-test/"
cp "$ROOT/mac/apps/bundle.sh" "$ROOT/mac/apps/icon.sh" "$REPO/mac/apps/"
cp "$ROOT/mac/apps/icons/pledge.svg" "$ROOT/mac/apps/icons/render.swift" "$REPO/mac/apps/icons/"
cp "$ROOT/mac/apps/bundle/pledge.plist" "$REPO/mac/apps/bundle/"
( cd "$REPO" && git init -q . && git config user.email t@example.org && git config user.name t && git add -A && git commit -q -m one ) || exit 2

stub() { cat > "$T/stubs/$1"; chmod 755 "$T/stubs/$1"; }
# The test's clock. A second of the script passes only once the stand-in for the person has done all the script asked
# of them so far. Where that stand-in leaves undone what the script waits for, it writes into $STUBS/instant how many of
# the script's seconds pass at once. The stand-ins themselves sleep with /bin/sleep.
stub sleep <<'S'
#!/bin/sh
log=$(ls -t "$HOME"/procession-archives/hand-checks/pledge-app-*.log 2> /dev/null | head -n 1)
person=$(cat "$STUBS/person" 2> /dev/null)
. "$STANDIN_HELPERS"
behind() {
  [ -n "$log" ] && [ -n "$person" ] && kill -0 "$person" && [ "$(cat "$STUBS/handled" || echo 0)" -lt "$(grep -c '^NOW: ' "$log")" ]
}
hang_wait '! behind' 
left=$(cat "$STUBS/instant" 2> /dev/null)
[ "${left:-0}" -gt 0 ] || exec /bin/sleep "$@"
echo "$((left - 1))" > "$STUBS/instant"
S
# swift build makes the two programs the script uses.
stub swift <<'S'
#!/bin/sh
[ "$1" = --version ] && { echo "Swift version 0.0 (stand-in)"; exit 0; }
# The icon's drawing, which icon.sh runs: the ten files of an iconset.
case "$1" in */render.swift) for n in 16x16 16x16@2x 32x32 32x32@2x 128x128 128x128@2x 256x256 256x256@2x 512x512 512x512@2x; do echo png > "$3/icon_$n.png"; done; exit 0 ;; esac
show=0
while [ "$#" -gt 0 ]; do case "$1" in --scratch-path) out=$2/release; shift ;; --show-bin-path) show=1 ;; esac; shift; done
[ "$show" = 0 ] || { echo "$out"; exit 0; }
if [ -e "$STUBS/red" ]; then echo "$STUBS/mac/apps/Sources/PledgeApp/KeysPane.swift:3:1: error: stand-in"; exit 1; fi
mkdir -p "$out" && cp "$STUBS/front-checks" "$STUBS/pledge-app" "$out/"
S
# iconutil packs the iconset into the one file.
stub iconutil <<'S'
#!/bin/sh
[ "$1 $2" = "-c icns" ] && [ "$3" = -o ] && [ -d "$5" ] || exit 2
echo icns > "$4"
S
. "$HERE/../found.sh"
export STANDIN_HELPERS=$HERE/../found.sh
stub front-checks <<'S'
#!/bin/sh
[ "$1" = --pledge ] && [ -x "$2" ] || exit 2
if [ -e "$STUBS/skips" ]; then echo "SKIPPED the checks against a real pledge serve"; fi
# As a Mac's front-checks always says.
echo "SKIPPED the checks against a real preserve serve: a Mac's preserve takes no local target"
echo "2 checks, 0 failures"
S
stub cargo <<S
#!/bin/sh
while [ "\$#" -gt 0 ]; do [ "\$1" != --target-dir ] || dir=\$2; shift; done
mkdir -p "\$dir/debug" && ln -sf "$PLEDGE" "\$dir/debug/pledge"
S
# The look for an app that already runs is by the app's name, which another test's app carries too: here it finds one only
# where $STUBS/app-running is there. Every other look is by this test's directory and goes to the real pgrep.
stub pgrep <<S
#!/bin/sh
case "\$*" in *pledge.app/Contents/MacOS/pledge-app*) [ -e "\$STUBS/app-running" ]; exit ;; esac
exec $(command -v pgrep) "\$@"
S
stub pbcopy <<'S'
#!/bin/sh
cat > "$STUBS/clipboard"
S
stub pbpaste <<'S'
#!/bin/sh
cat "$STUBS/clipboard"
S
# The app: for each new line "NOW: ..." of the record it does what the person would press. $STUBS/bad makes it wrong in two
# ways: it retires without waiting for the confirmation, and Copy public key copies something else.
stub pledge-app <<'S'
#!/bin/sh
d=$2
P=$d/../bin/pledge
c() { "$P" "$@" --socket-dir "$d"; }
fp() { c keys list | awk '$1 == "shared" { print $2; exit }'; }
asked() { grep -o 'Allow? \[y/N\]' "$d/../serve.out" | wc -l; }
. "$STANDIN_HELPERS"
echo $$ > "$STUBS/person"
seen=0
act() {
  log=$(ls -t "$HOME"/procession-archives/hand-checks/pledge-app-*.log | head -n 1)
  total=$(grep -c '^NOW: ' "$log")
  while [ "$seen" -lt "$total" ]; do
    seen=$((seen + 1))
    line=$(grep '^NOW: ' "$log" | sed -n "${seen}p")
    case "$line" in
      *"press Copy public key"*)
        if [ -e "$STUBS/bad" ]; then echo "a secret of the person" > "$STUBS/clipboard"; echo "$HANG_GUARD" > "$STUBS/instant"
        else c keys list | sed -n 's/^shared  *SHA256:[^ ]*  //p' | tr -d '\n' > "$STUBS/clipboard"
        fi ;;
      *"press Retire; in the alert that comes, press Cancel"*)
        # The wrong app: it retires, and pledge has asked about it before this counts as done.
        if [ -e "$STUBS/bad" ]; then
          before=$(asked)
          c keys retire "$(fp)" > /dev/null 2>&1 &
          hang_wait '[ "$(asked)" -gt "$before" ]' 
        fi ;;
      *"confirm with Retire"*) f=$(fp); [ -z "$f" ] || { c keys retire "$f" > /dev/null 2>&1 & } ;;
      *"confirm with Withdraw"*) c agents withdraw "$(c agents list | awk '$1 == "active" { print $2; exit }')" > /dev/null 2>&1 ;;
      *"press Admit on "*) c programs admit /usr/bin/example-one > /dev/null 2>&1 & ;;
      *"press Forget on "*) c programs forget /usr/bin/example-two > /dev/null 2>&1 & ;;
      *"choose Quit"*) echo "$seen" > "$STUBS/handled"; exit 0 ;;
    esac
    echo "$seen" > "$STUBS/handled"
  done
}
stand_while '[ -x "$P" ] && { act; true; }' 
S

yes_file() { i=0; : > "$T/answers"; while [ "$i" -lt 60 ]; do echo y >> "$T/answers"; i=$((i + 1)); done; }
yes_file
RUN=$REPO/crates/p-ledge/mac/hand-test/app-run.sh
STATE=$T/home/procession-archives/hand-checks/pledge-app.state
# go ARGUMENTS...: one run under limits of the kernel; RC, its output in $T/out.
go() {
  rm -f "$T/stubs/person" "$T/stubs/handled" "$T/stubs/instant"
  (ulimit -t 60; ulimit -f 1000000
   HOME=$T/home STUBS=$T/stubs PATH="$T/stubs:$PATH" APP_RUN_TTY=$T/answers APP_RUN_BASE=$T/b HANG_GUARD=$HANG_GUARD \
     sh "$RUN" --any-os "$@") < /dev/null > "$T/out" 2>&1
  RC=$?
}
steps() { sed -n 's/^== step \([0-9]*\):.*/\1/p' "$T/out" | tr '\n' ' '; }
nothing_left() { [ -z "$(ls "$T/b")" ] && [ ! -e "$STATE" ] && ! pgrep -f "$T/b/" > /dev/null; }
record() { tail -n 1 "$T/out"; }

go
check "a whole run: every step as expected" \
  '[ "$RC" = 0 ] && [ "$(steps)" = "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 " ] && grep -qx "every step as expected or to see" "$T/out"'
check "pledge asked about the retirement, the admission and the lifted block, and the script answered those three" \
  '[ "$(grep -c "the script answers pledge.s question: yes" "$(record)")" = 3 ] && grep -q "^pledge asks: .*/usr/bin/example-two" "$T/out"'
check "the record is the last line, names its part and its commit" \
  'grep -qx "part: all" "$(record)" && grep -qx "this record is for the commit $(git -C "$REPO" rev-parse HEAD)" "$(record)"'
check "it leaves nothing" nothing_left

go --phase build
check "--phase build: the builds and the checks, nobody asked, no app" \
  '[ "$RC" = 0 ] && [ "$(steps)" = "1 2 3 15 " ] && ! grep -q "^NOW: " "$T/out" && grep -qx "part: build" "$(record)" && nothing_left'
go --phase look
check "--phase look: no front-checks, every look" '[ "$RC" = 0 ] && [ "$(steps)" = "1 2 4 5 6 7 8 9 10 11 12 13 14 15 " ] && nothing_left'

: > "$T/stubs/bad"
go --phase look
check "an app that retires before the confirmation differs at step 8" '[ "$RC" = 1 ] && grep -q "^8: differs: " "$T/out"'
check "a wrong copy differs at step 7, and the clipboard is written nowhere" \
  'grep -q "^7: differs: the clipboard holds something else" "$T/out" && ! grep -rq "a secret of the person" "$T/home" "$T/out"'
check "it still leaves nothing" nothing_left
rm "$T/stubs/bad"

: > "$T/stubs/skips"
go --phase build
check "a skipped check differs" '[ "$RC" = 1 ] && grep -q "^3: differs: front-checks skipped" "$T/out"'
rm "$T/stubs/skips"
: > "$T/stubs/red"
go --phase build
check "a build that fails stops at step 2 with the compiler's line" \
  '[ "$RC" = 1 ] && grep -q "^  .*KeysPane.swift:3:1: error: stand-in" "$T/out" && grep -q "^2: STOP: " "$T/out" && nothing_left'
rm "$T/stubs/red"

: > "$T/stubs/app-running"
go --phase look
check "an app that already runs: refused, nothing started" '[ "$RC" = 2 ] && grep -q "pledge.s app is running" "$T/out" && nothing_left'
rm "$T/stubs/app-running"

mkdir "$T/b/pa.abc123"
mkdir -p "$(dirname "$STATE")" && printf 'R=%s\n' "$T/b/pa.abc123" > "$STATE"
go
check "over what is left: refused" '[ "$RC" = 2 ] && grep -q -- "--undo" "$T/out" && [ -d "$T/b/pa.abc123" ]'
go --undo
check "--undo removes it" '[ "$RC" = 0 ] && nothing_left'
printf 'R=%s\n' "$T/home" > "$STATE"
go --undo
check "--undo removes no directory it did not make" '[ "$RC" = 1 ] && [ -d "$T/home" ]'
rm -f "$STATE"

if [ "$FAILS" = 0 ]; then echo "app-run-test: all as expected"; exit 0; fi
echo "app-run-test: $FAILS failed"
exit 1
