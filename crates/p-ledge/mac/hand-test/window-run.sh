#!/bin/sh
# The operator's hand check of the window on a Mac, as one run: the questions of pledge that are asked in the window, with the
# buttons they have, shown by the real window and read by pledge's own code. It starts no pledge serve, holds no key, asks
# nothing of a key holder and signs nothing: what it checks is the window (what it shows, its buttons, how it closes) and what
# pledge makes of each button. What a touch does after a button is the key holder's and is checked in the first approval
# (first-approval-on-a-mac.md); this run says where a touch would come. One record of it. The operator's, on a Mac, in a
# terminal of the logged-in session (not over ssh), in the checkout that is on the commit to check, from the root of the
# checkout:
#   sh crates/p-ledge/mac/hand-test/window-run.sh --commit COMMIT
#   sh crates/p-ledge/mac/hand-test/window-run.sh --undo
# It needs the Command Line Tools (swiftc, make) and cargo, no identity, no profile and no network but what cargo needs for
# the crates it builds. The window runs from an unsigned build, in a directory of this run: the build/ of the checkout is not
# touched.
# Exit code: 0 every step as expected or to see, or the undo is done; 1 a step differed, the run stopped or something is left;
# 2 it could not start.
#
# Whenever a step needs a person, it says first what to press, then the window opens; a window nobody answers closes by itself
# after 2 minutes, which the step then reports as a difference. A step marked to see has no known answer: the script asks what
# was seen, and "y" says that it was what the step names; anything else is written down as it is typed.
#
# The steps, each with what it runs ($W is the window program, $V its drive, $A the tool of pledge's own code; all in this
# run's directory):
#   1  the checkout is on COMMIT, tracked files unchanged:   git rev-parse HEAD; git diff --quiet HEAD
#   2  the builds:  make -C $R/mac dialog dialog-drive;  cargo build -p p-ledge --example dialog-ask --target-dir $R/target
#   3  the question of a setup, shown by the window alone:   $V $W go-on
#        press Go on to the touch:   showing, version 2; chose button 1: Go on to the touch
#        look at what the window shows (to see): the title, six lines, the sentence, the button Go on to the touch beside Decline
#   4  the same, press Decline:      declined
#   5  the same, close the window with the red button in its title bar:   closed by the person
#   6  the question about an unknown program:   $V $W admission
#        press Admit generally:    chose button 2: Admit generally
#        press Block this program: chose button 3: Block this program
#        look at what the window shows (to see): three buttons and Decline, none cut, the sentence about the touch
#   7  nobody answers:   $V $W admission --timeout 5000      the window goes away by itself; closed at the deadline
#   8  pledge's own code asks the question of a setup in the window:   $A $W go-on
#        press Go on to the touch:   go on: the person went on to the touch (this is no yes)
#        press Decline:              go on: no
#   9  pledge's own code asks about an unknown program, which may be admitted generally:   $A $W admission --general
#        Admit once: admission: admit once;  Admit generally: admission: admit generally;  Block this program: admission: block;
#        Decline: admission: decline once
#  10  the same for a program that may not be admitted generally:   $A $W admission
#        the window has no button Admit generally (to see); Block this program: admission: block;  Admit once: admission: admit once
#  11  a request, as before:   $A $W request     the window has the button Decline and no other (to see); Decline: request: declined
#  12  the question is no longer wanted:   $A $W go-on --cancel-after 3000    the window goes away by itself; the question was no longer wanted
#  13  nothing of the run is left:   pgrep -fl on this run's directory
# WHAT THIS DOES NOT SHOW: the touch of the key holder after a button (first-approval-on-a-mac.md, steps 22 and 24 of its
# run, and the setup's own run); that a click can be sent by a program, which is why a click on Admit generally is followed by a
# presence check in pledge (tested against a model of a Mac, not here); VoiceOver; a screen with another scale. Valid for the
# commit it names.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
MAC=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$MAC/../../.." && pwd -P) || exit 2

usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/window-run.sh --commit COMMIT
      builds the window and pledge's tool for it in a directory of this run, asks the questions of pledge through the window
      one after the other, and says what to press. It makes no key, starts no pledge serve and keeps nothing but its record
  sh crates/p-ledge/mac/hand-test/window-run.sh --undo
      takes away what an earlier run left that this script made, and says what is still there
  --commit COMMIT   the commit this checkout must be on (any form git resolves to a commit)
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

# Where the answers are typed: the terminal. Only the test of this script (tests/window-run-test.sh) gives another.
TTY=${WINDOW_RUN_TTY:-/dev/tty}
MODE=run COMMIT='' ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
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
STATE=$RECORDS/window.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

if [ "$MODE" = run ]; then
  [ -n "$COMMIT" ] || refuse "--commit is needed: the commit this check is for"
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/window-run.sh --undo"
  for tool in git cargo make swiftc pgrep awk grep sed sleep date mktemp cp tee; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed (the Command Line Tools: xcode-select --install)"
  done
  # Each answer is typed at the terminal, not read from the script's own input.
  ( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
fi
# Opened once, so that each answer is the next line, whether it is a terminal or the file of a test.
if [ "$MODE" = run ]; then exec 3< "$TTY" || refuse "cannot read $TTY"; fi

RECORD=$RECORDS/window-$(date -u +%Y%m%dT%H%M%SZ)-$$.log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/window-run.XXXXXX") || refuse "cannot make a temporary directory"
R=$(cd "$WORK" && pwd -P) || refuse "cannot read the temporary directory's path"
WORK=$R
: > "$WORK/verdicts"

STARTED=0 STEP='' DIFF=0 DIFFS=0 RC=0

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  kill_children
  rm -rf "$WORK"
  if [ -z "$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)" ]; then rm -f "$STATE"; else say "STILL THERE: a process under $R; sh crates/p-ledge/mac/hand-test/window-run.sh --undo"; fi
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

# kill_children: a process whose command starts under this run's directory.
kill_children() {
  pids=$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)
  [ -z "$pids" ] || { say "ending left processes: $(echo $pids)"; kill $pids 2> /dev/null; sleep 1; }
}

save() { printf 'R=%s\n' "$R" > "$STATE"; }

# undo: ends a process of an earlier run and removes its directory, and says what is still there.
undo() {
  [ -f "$STATE" ] || { say "no earlier run left a state file"; return 0; }
  old=$(sed -n 's/^R=//p' "$STATE")
  case "$old" in "${TMPDIR:-/tmp}"/window-run.*|/tmp/window-run.*) ;; *) say "the state file names a directory this script did not make: $old"; return 1 ;; esac
  pids=$(pgrep -f "$old/" 2> /dev/null || true)
  [ -z "$pids" ] || { say "ending: $(echo $pids)"; kill $pids 2> /dev/null; sleep 1; }
  rm -rf "$old"
  if [ -e "$old" ] || [ -n "$(pgrep -f "$old/" 2> /dev/null || true)" ]; then
    say "STILL THERE: $old or a process under it"; return 1
  fi
  rm -f "$STATE"
  say "removed $old and ended what ran under it"
}

if [ "$MODE" = undo ]; then
  say "== undo"
  undo
  rc=$?
  rm -rf "$WORK"
  say "the record: $RECORD"
  exit "$rc"
fi

# run LINE: shows it and runs it as the shell reads it; RC is its status, what it printed is in $WORK/out and the record.
run() {
  say "+ $1"
  : > "$WORK/out"
  echo 255 > "$WORK/rc"
  { ( eval "$1" ) < /dev/null 2>&1; echo "$?" > "$WORK/rc"; } | tee -a "$RECORD" "$WORK/out"
  [ -z "$(tail -c 1 "$WORK/out")" ] || say ""
  RC=$(cat "$WORK/rc")
  say "(exit $RC)"
}

begin() { STEP=$1; DIFF=0; say ""; say "== step $1: $2"; }
differ() { DIFF=1; DIFFS=$((DIFFS + 1)); say "differs: $*"; printf '%s: differs: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }
see() { say "to see: $*"; printf '%s: to see: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }
finish() {
  if [ "$DIFF" = 0 ]; then say "as expected"; echo "$STEP: as expected" >> "$WORK/verdicts"; fi
  STEP=''
}
stop() {
  say "STOP: $*"
  [ -z "$STEP" ] || printf '%s: STOP: %s\n' "$STEP" "$*" >> "$WORK/verdicts"
  summary
  leave 1
}

said() { grep -v '^$' "$WORK/out" | tail -n 3 | awk 'NR > 1 { printf " / " } { printf "%s", $0 } END { print "" }'; }
has() { grep -qF -- "$1" "$WORK/out"; }
expect() { has "$1" || differ "expected \"$1\"; it said: $(said)"; }
must() { [ "$RC" = 0 ] || stop "step $STEP failed (exit $RC): $(said)"; }

summary() {
  say ""
  say "== summary, step by step"
  while IFS= read -r line; do say "$line"; done < "$WORK/verdicts"
  if [ "$DIFFS" = 0 ]; then say "every step as expected or to see"; else say "$DIFFS steps differed"; fi
}

trap 'say "interrupted"; leave 1' INT TERM
trap '[ -z "$STEP" ] || { say "ended in step $STEP"; leave 1; }' EXIT

# asked QUESTION: what the person saw, typed at the terminal: "y" says it was as the step names, anything else is written down.
asked() {
  printf '%s\n' "$1" >> "$RECORD"
  printf '%s\nType y if so, otherwise what you saw, then return: ' "$1"
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  printf 'answered: %s\n' "$ANSWER" >> "$RECORD"
  [ "$ANSWER" = y ] || differ "$1 -- answered: $ANSWER"
}

# press WHAT LINE: says what to press, then runs LINE, which opens the window and ends when the person has pressed.
press() {
  say "NOW: $1"
  run "$2"
}

# -- 1 the checkout ------------------------------------------------------------------------------------------------------------
STARTED=1
save
begin 1 "the checkout is on $COMMIT, tracked files unchanged"
run "git -C $ROOT rev-parse HEAD"; must
HEAD_COMMIT=$(tr -d '\n' < "$WORK/out" | awk '{ print $1 }')
WANT=$(git -C "$ROOT" rev-parse --verify "$COMMIT^{commit}" 2> /dev/null) || stop "this checkout has no commit $COMMIT"
[ "$HEAD_COMMIT" = "$WANT" ] || differ "this checkout is on $HEAD_COMMIT, not on $WANT"
run "git -C $ROOT diff --quiet HEAD"
[ "$RC" = 0 ] || differ "tracked files of the checkout are changed: the result would not be for the commit"
finish
[ "$DIFFS" = 0 ] || stop "the checkout is not the commit to check"

# -- 2 the builds ------------------------------------------------------------------------------------------------------------------
begin 2 "the builds"
# The Makefile builds into build/ of the directory it is in: a copy of the sources, so that the checkout's own build/ stays as it is.
mkdir -p "$R/mac" || stop "cannot make $R/mac"
cp -R "$MAC/src" "$MAC/dialog" "$MAC/tools" "$MAC/Makefile" "$R/mac/" || stop "cannot copy the sources"
run "make -C $R/mac dialog dialog-drive"; must
W=$R/mac/build/pledge-dialog
V=$R/mac/build/pledge-dialog-drive
[ -x "$W" ] && [ -x "$V" ] || stop "the build made no $W or no $V"
run "cd $ROOT && cargo build -p p-ledge --example dialog-ask --target-dir $R/target"; must
A=$R/target/debug/examples/dialog-ask
[ -x "$A" ] || stop "the build made no $A"
finish

# -- 3 to 5 the question of a setup, by the window alone -----------------------------------------------------------------------
begin 3 "the question of a setup: the window alone, Go on to the touch"
press "type a few letters in the terminal, then in the window that opens press Go on to the touch." "$V $W go-on --timeout 120000"
expect "showing, version 2"; expect "chose button 1: Go on to the touch"
asked "Did the window show: the title \"set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection\" in bold; six lines, each a small grey label and its value below it (site, person, broker, TLS root, approvals CA, SSH CA), in that order; the sentence \"This window cannot approve anything. Where the Mac asks for your touch, only the touch does.\"; and below it two buttons, Go on to the touch and Decline, the second at the right edge; no menu, no icon in the Dock; and did it keep the keyboard where it was (a letter typed while it was up arrived in the terminal)?"
finish

begin 4 "the same, Decline"
press "in the window that opens, press Decline." "$V $W go-on --timeout 120000"
expect "declined"
finish

begin 5 "the same, the window closed with the red button"
press "in the window that opens, close it with the red button in its title bar." "$V $W go-on --timeout 120000"
expect "closed by the person"
finish

# -- 6 the question about an unknown program, by the window alone -----------------------------------------------------------
begin 6 "the question about an unknown program: the window alone"
press "in the window that opens, press Admit generally." "$V $W admission --timeout 120000"
expect "chose button 2: Admit generally"
press "in the window that opens, press Block this program." "$V $W admission --timeout 120000"
expect "chose button 3: Block this program"
asked "Did the window show: the title \"an unknown program asks to use your SSH key\"; the lines program, what and namespace; and four buttons, Admit once, Admit generally, Block this program and Decline, in a row or one under the other, none cut and Decline last at the right edge?"
finish

# -- 7 nobody answers ----------------------------------------------------------------------------------------------------------------
begin 7 "nobody answers"
say "NOW: touch nothing: the window goes away by itself after 5 seconds."
run "$V $W admission --timeout 5000"
expect "closed at the deadline"
finish

# -- 8 pledge's own code, the question of a setup ------------------------------------------------------------------------------
begin 8 "pledge's own code asks the question of a setup in the window"
press "in the window that opens, press Go on to the touch." "$A $W go-on"
expect "go on: the person went on to the touch (this is no yes)"
press "in the window that opens, press Decline." "$A $W go-on"
expect "go on: no"
finish

# -- 9 pledge's own code, an unknown program that may be admitted generally ---------------------------------------------------
begin 9 "pledge's own code asks about an unknown program that may be admitted generally"
press "press Admit once." "$A $W admission --general"
expect "admission: admit once"
press "press Admit generally." "$A $W admission --general"
expect "admission: admit generally"
press "press Block this program." "$A $W admission --general"
expect "admission: block"
press "press Decline." "$A $W admission --general"
expect "admission: decline once"
see "admitting generally is the click only here; pledge follows it with a presence check of the key holder's that names the program"
finish

# -- 10 and one that may not -------------------------------------------------------------------------------------------------------
begin 10 "the same for a program that may not be admitted generally"
press "look at the buttons, then press Block this program." "$A $W admission"
expect "admission: block"
asked "Were the buttons Admit once, Block this program and Decline, and no Admit generally?"
press "press Admit once." "$A $W admission"
expect "admission: admit once"
finish

# -- 11 a request ------------------------------------------------------------------------------------------------------------------
begin 11 "a request, as before"
press "look at the buttons, then press Decline." "$A $W request"
expect "request: declined"
asked "Was Decline the only button, and the sentence \"This window cannot approve anything. It can only decline.\"?"
finish

# -- 12 the question is no longer wanted -------------------------------------------------------------------------------------------
begin 12 "the question is no longer wanted"
say "NOW: touch nothing: pledge takes the question back after 3 seconds and the window goes away by itself."
run "$A $W go-on --cancel-after 3000"
expect "the question was no longer wanted"
finish

# -- 13 what is left ---------------------------------------------------------------------------------------------------------------
begin 13 "nothing of the run is left"
LEFT=$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)
[ -z "$LEFT" ] || differ "processes of the run are still there: $(echo $LEFT)"
finish

summary
if [ "$DIFFS" = 0 ]; then leave 0; else leave 1; fi
