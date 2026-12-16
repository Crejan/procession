#!/bin/sh
# The flow of window-run.sh, against stand-ins for make, cargo, swiftc and the three programs it starts. It runs on any
# system. It shows nothing of a window or of macOS: what the window shows and what a button does is what the script is for. It
# shows that the script compares what the programs print with the words it expects, says where they differ, asks about a
# window while it is up and counts an answer that comes after it ended as a difference, takes what a person answers at the
# terminal as a difference unless it is y, runs only the steps it is told to, leaves the checkout's own build/ alone, refuses
# what it must refuse and takes away what it made. The answers come from a file: that typed-ahead letters are dropped at a
# terminal is not shown here.
#   sh crates/p-ledge/mac/hand-test/tests/window-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
. "$HERE/../found.sh" || exit 2
export HANG_GUARD
export STANDIN_HELPERS=$HERE/../found.sh
SCRIPT=$HERE/../window-run.sh
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/window-run-test.XXXXXX") || exit 2
trap 'rm -rf "$T"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

# A checkout the script can look at: a git repository with the script and the sources it copies, and a build/ of its own.
mkdir -p "$T/repo/crates/p-ledge/mac/hand-test" "$T/repo/crates/p-ledge/mac/src" "$T/repo/crates/p-ledge/mac/dialog" \
  "$T/repo/crates/p-ledge/mac/tools" "$T/home" "$T/stubs" "$T/tmp"
cp "$SCRIPT" "$T/repo/crates/p-ledge/mac/hand-test/window-run.sh"
: > "$T/repo/crates/p-ledge/mac/src/a.swift"
: > "$T/repo/crates/p-ledge/mac/Makefile"
printf 'build/\n' > "$T/repo/.gitignore"
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
mkdir -p "$T/repo/crates/p-ledge/mac/build"
echo mine > "$T/repo/crates/p-ledge/mac/build/keep"

# make builds the two programs in the build/ of the directory it is given; cargo builds the example under --target-dir.
cat > "$T/stubs/make" <<'STUB'
#!/bin/sh
[ "$1" = -C ] || exit 3
mkdir -p "$2/build" || exit 3
: > "$2/build/pledge-dialog"; chmod +x "$2/build/pledge-dialog"
cat > "$2/build/pledge-dialog-drive" <<'DRIVE'
#!/bin/sh
exec sh "$STUBS/pop" v
DRIVE
chmod +x "$2/build/pledge-dialog-drive"
STUB
cat > "$T/stubs/cargo" <<'STUB'
#!/bin/sh
while [ "$#" -gt 0 ]; do [ "$1" = --target-dir ] && { dir=$2; break; }; shift; done
mkdir -p "$dir/debug/examples" || exit 3
cat > "$dir/debug/examples/dialog-ask" <<'ASK'
#!/bin/sh
exec sh "$STUBS/pop" a
ASK
chmod +x "$dir/debug/examples/dialog-ask"
STUB
printf '#!/bin/sh\nexit 0\n' > "$T/stubs/swiftc"
# The test's clock. The second the script gives a window it holds open passes once that stand-in has settled: it holds
# ($STUBS/holding), or it has ended (the script's rc file of it is there). The stand-ins sleep with /bin/sleep.
cat > "$T/stubs/sleep" <<'STUB'
#!/bin/sh
[ "$1" = 1 ] || exec /bin/sleep "$@"
. "$STANDIN_HELPERS"
hang_wait '[ -e "$STUBS/holding" ] || ls "$TMPDIR"/window-run.*/rc' 
STUB
# pop NAME: the first line of the queue of that program, printed with its \n as line breaks. A line that starts with HOLD is
# a window that stays up: it ends only when the script, after starting it, has said what to press, as a person would end it.
# If that never comes it ends by itself, as at its deadline.
cat > "$T/stubs/pop" <<'STUB'
#!/bin/sh
f=$STUBS/$1.out
line=$(sed -n 1p "$f"); sed 1d "$f" > "$f.new"; mv "$f.new" "$f"
case "$line" in
  "HOLD "*)
    line=${line#HOLD }
    . "$STANDIN_HELPERS"
    told() { awk '/^\+ /{ told = 0 } /^NOW: /{ told = 1 } END { exit !told }' "$HOME"/procession-archives/hand-checks/window-*.log; }
    : > "$STUBS/holding"
    hang_wait told || { echo "after 20.0 s: closed at the deadline"; rm -f "$STUBS/holding"; exit 0; }
    rm -f "$STUBS/holding" ;;
esac
printf '%b\n' "$line"
STUB
chmod +x "$T/stubs/make" "$T/stubs/cargo" "$T/stubs/swiftc" "$T/stubs/pop" "$T/stubs/sleep"

# What the programs print, in the order the script starts them (V the drive, A pledge's tool), when every press is the one asked for.
queues() {
  cat > "$T/stubs/v.out" <<'V'
HOLD 6 lines, 1 buttons besides Decline\nafter 0.1 s: showing, version 2\nafter 3.0 s: chose button 1: Go on to the touch
after 2.0 s: declined
after 2.0 s: closed by the person
HOLD after 2.0 s: chose button 2: Admit generally
after 2.0 s: chose button 3: Block this program
after 5.0 s: closed at the deadline
V
  cat > "$T/stubs/a.out" <<'A'
go on: the person went on to the touch (this is no yes)
go on: no
admission: admit once
admission: admit generally
admission: block
admission: decline once
HOLD admission: block
admission: admit once
HOLD request: declined
after 3.0 s: the question was no longer wanted
A
}
# The lines typed at the terminal in a whole run: an empty one is the return that opens a held window (steps 3, 6, 10, 11).
answers() { printf '%s\n' '' y y y y y y y '' y y y y '' y '' y y > "$T/answers"; }

# run_script ARGS: the script, in the checkout's place, with the stand-ins first on the path and the answers from a file.
run_script() {
  (
    cd "$T/repo" && STUBS=$T/stubs HOME=$T/home TMPDIR=$T/tmp WINDOW_RUN_TTY=$T/answers PATH=$T/stubs:$PATH \
      sh crates/p-ledge/mac/hand-test/window-run.sh --any-os "$@"
  ) > "$T/out" 2>&1
  RC=$?
}
export STUBS=$T/stubs
record() { cat "$T"/home/procession-archives/hand-checks/window-*.log 2> /dev/null; }
clear_records() { rm -f "$T"/home/procession-archives/hand-checks/window-*.log; }

# -- every press as asked: exit 0 ---------------------------------------------------------------------------------------
queues; answers
run_script
check "every press as asked ends with exit 0, without a commit named" '[ "$RC" = 0 ]'
check "and says so" 'grep -qF "every step as expected or to see" "$T/out"'
check "the record names the commit the checkout is on" 'record | grep -qF "this record is for the commit $COMMIT"'
check "the question of a setup is asked in the window and its answer read" 'grep -qF "chose button 1: Go on to the touch" "$T/out"'
check "every question is asked before the script says what to press" '[ "$(record | sed -n "/^== step 3:/,/^NOW: /p" | grep -c "^answered: y")" = 7 ]'
check "the checkout's own build/ is as it was" '[ "$(cat "$T/repo/crates/p-ledge/mac/build/keep")" = mine ] && [ ! -e "$T/repo/crates/p-ledge/mac/build/pledge-dialog" ]'
check "nothing of the run is left" '[ -z "$(ls "$T/tmp")" ] && [ ! -e "$T/home/procession-archives/hand-checks/window.state" ]'
check "the record holds every step" '[ "$(record | grep -c "^== step ")" = 13 ]'

# -- a button other than the one asked for: a step differs ---------------------------------------------------------------
clear_records; queues; answers
sed -i.bak 's/^after 2.0 s: declined$/after 2.0 s: chose button 1: Go on to the touch/' "$T/stubs/v.out"
run_script
check "a window that went on where Decline was pressed makes the run differ" '[ "$RC" = 1 ]'
check "and the summary names the step" 'grep -q "^4: differs: expected \"declined\"" "$T/out"'

clear_records; queues; answers
sed -i.bak 's/^admission: admit generally$/admission: admit once/' "$T/stubs/a.out"
run_script
check "a button that pledge reads as another answer makes the run differ" '[ "$RC" = 1 ] && grep -q "^9: differs: expected \"admission: admit generally\"" "$T/out"'

# -- only named steps ------------------------------------------------------------------------------------------------------------
clear_records; queues
grep -v -e "closed by the person" -e "after 2.0 s: declined" "$T/stubs/v.out" > "$T/v.named"; cp "$T/v.named" "$T/stubs/v.out"
printf '%s\n' '' y y y y y y y '' y y y y > "$T/answers"
run_script --steps 6,3 --commit "$COMMIT"
check "--steps runs the named steps with the checkout, the builds and the leftovers, and nothing else" \
  '[ "$RC" = 0 ] && [ "$(record | sed -n "s/^== step \([0-9]*\):.*/\1/p" | tr "\n" " ")" = "1 2 3 6 13 " ]'
check "and the record says what was not run" 'record | grep -qF "NOT RUN, this record says nothing of them: steps 4 5 7 8 9 10 11 12"'
run_script --steps 3,14
check "a step there is not: refused, nothing run" '[ "$RC" = 2 ] && grep -q "there is no step 14" "$T/out"'

# -- what the person saw ---------------------------------------------------------------------------------------------------------
clear_records; queues; printf '%s\n' '' y y y y y y y '' y y y 'the button was cut' > "$T/answers"
cp "$T/v.named" "$T/stubs/v.out"
run_script --steps 3,6
check "an answer that is not y is a difference, written as it was typed" '[ "$RC" = 1 ] && grep -q "^6: differs: .*none cut? -- answered: the button was cut" "$T/out"'

# A window that is gone when the first answer arrives: this one ends at once.
clear_records; queues; printf '%s\n' '' y y y y y y y > "$T/answers"
sed -i.bak '1s/^HOLD //' "$T/stubs/v.out"
run_script --steps 3
check "an answer that arrives after the window ended is a difference" '[ "$RC" = 1 ] && grep -q "^3: differs: the window took the keyboard, or ended by itself" "$T/out"'
check "and nothing more is asked about a window that is gone" '[ "$(record | grep -c "^answered: ")" = 1 ]'

# -- what it refuses ---------------------------------------------------------------------------------------------------------------
clear_records; queues; answers
run_script --commit 0000000000000000000000000000000000000000
check "a commit the checkout does not have: stopped" '[ "$RC" = 1 ] && grep -q "has no commit" "$T/out"'
echo changed >> "$T/repo/crates/p-ledge/mac/Makefile"
run_script
check "a changed tracked file: the result would not be for the commit" '[ "$RC" = 1 ] && grep -q "tracked files of the checkout are changed" "$T/out"'
git -C "$T/repo" checkout -q -- crates/p-ledge/mac/Makefile

# -- undo ------------------------------------------------------------------------------------------------------------------------------
clear_records
run_script --undo
check "undo with nothing left says so" '[ "$RC" = 0 ] && grep -q "no earlier run left a state file" "$T/out"'
mkdir -p "$T/tmp/window-run.left"
printf 'R=%s\n' "$T/tmp/window-run.left" > "$T/home/procession-archives/hand-checks/window.state"
run_script --undo
check "undo removes what a run left" '[ "$RC" = 0 ] && [ ! -e "$T/tmp/window-run.left" ] && [ ! -e "$T/home/procession-archives/hand-checks/window.state" ]'
printf 'R=%s\n' "$T/home" > "$T/home/procession-archives/hand-checks/window.state"
run_script --undo
check "undo never removes a directory the script did not make" '[ "$RC" = 1 ] && [ -d "$T/home" ]'
rm -f "$T/home/procession-archives/hand-checks/window.state"
printf 'R=%s\n' "$T/tmp/window-run.left" > "$T/home/procession-archives/hand-checks/window.state"
queues; answers
run_script --commit "$COMMIT"
check "a run refuses to start over what an earlier one left" '[ "$RC" = 2 ] && grep -q "window-run.sh --undo" "$T/out"'

if [ "$FAILS" = 0 ]; then echo "all as expected"; exit 0; fi
echo "$FAILS checks failed"
exit 1
