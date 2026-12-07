#!/bin/sh
# The flow of window-run.sh, against stand-ins for make, cargo, swiftc and the three programs it starts. It runs on any
# system. It shows nothing of a window or of macOS: what the window shows and what a button does is what the script is for. It
# shows that the script compares what the programs print with the words it expects, says where they differ, takes what a
# person answers at the terminal as a difference unless it is y, leaves the checkout's own build/ alone, refuses what it must
# refuse and takes away what it made.
#   sh crates/p-ledge/mac/hand-test/tests/window-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
SCRIPT=$HERE/../window-run.sh
T=$(mktemp -d "${TMPDIR:-/tmp}/window-run-test.XXXXXX") || exit 2
trap 'rm -rf "$T"' EXIT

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
# pop NAME: the first line of the queue of that program, printed with its \n as line breaks.
cat > "$T/stubs/pop" <<'STUB'
#!/bin/sh
f=$STUBS/$1.out
line=$(sed -n 1p "$f"); sed 1d "$f" > "$f.new"; mv "$f.new" "$f"
printf '%b\n' "$line"
STUB
chmod +x "$T/stubs/make" "$T/stubs/cargo" "$T/stubs/swiftc" "$T/stubs/pop"

# What the programs print, in the order the script starts them (V the drive, A pledge's tool), when every press is the one asked for.
queues() {
  cat > "$T/stubs/v.out" <<'V'
1 lines, 1 buttons besides Decline\nafter 0.1 s: showing, version 2\nafter 3.0 s: chose button 1: Go on to the touch
after 2.0 s: declined
after 2.0 s: closed by the person
after 2.0 s: chose button 2: Admit generally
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
admission: block
admission: admit once
request: declined
after 3.0 s: the question was no longer wanted
A
}
answers() { printf 'y\ny\ny\ny\n' > "$T/answers"; }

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
run_script --commit "$COMMIT"
check "every press as asked ends with exit 0" '[ "$RC" = 0 ]'
check "and says so" 'grep -qF "every step as expected or to see" "$T/out"'
check "the question of a setup is asked in the window and its answer read" 'grep -qF "chose button 1: Go on to the touch" "$T/out"'
check "the checkout's own build/ is as it was" '[ "$(cat "$T/repo/crates/p-ledge/mac/build/keep")" = mine ] && [ ! -e "$T/repo/crates/p-ledge/mac/build/pledge-dialog" ]'
check "nothing of the run is left" '[ -z "$(ls "$T/tmp")" ] && [ ! -e "$T/home/procession-archives/hand-checks/window.state" ]'
check "the record holds every step" '[ "$(record | grep -c "^== step ")" = 13 ]'

# -- a button other than the one asked for: a step differs ---------------------------------------------------------------
clear_records; queues; answers
sed -i 's/^after 2.0 s: declined$/after 2.0 s: chose button 1: Go on to the touch/' "$T/stubs/v.out"
run_script --commit "$COMMIT"
check "a window that went on where Decline was pressed makes the run differ" '[ "$RC" = 1 ]'
check "and the summary names the step" 'grep -q "^4: differs: expected \"declined\"" "$T/out"'

clear_records; queues; answers
sed -i 's/^admission: admit generally$/admission: admit once/' "$T/stubs/a.out"
run_script --commit "$COMMIT"
check "a button that pledge reads as another answer makes the run differ" '[ "$RC" = 1 ] && grep -q "^9: differs: expected \"admission: admit generally\"" "$T/out"'

# -- what the person saw ---------------------------------------------------------------------------------------------------------
clear_records; queues; printf 'y\nthe button was cut\ny\ny\n' > "$T/answers"
run_script --commit "$COMMIT"
check "an answer that is not y is a difference, written as it was typed" '[ "$RC" = 1 ] && grep -q "^6: differs: .*answered: the button was cut" "$T/out"'

# -- what it refuses ---------------------------------------------------------------------------------------------------------------
clear_records; queues; answers
run_script
check "no commit named: refused, nothing run" '[ "$RC" = 2 ] && grep -q "NOT DONE: nothing was run" "$T/out"'
run_script --commit 0000000000000000000000000000000000000000
check "a commit the checkout does not have: stopped" '[ "$RC" = 1 ] && grep -q "has no commit" "$T/out"'
echo changed >> "$T/repo/crates/p-ledge/mac/Makefile"
run_script --commit "$COMMIT"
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
