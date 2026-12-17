#!/bin/sh
# The operator's hand check of the window on a Mac, as one run: the questions of pledge that are asked in the window, with the
# buttons they have, shown by the real window and read by pledge's own code. It starts no pledge serve, holds no key, asks
# nothing of a key holder and signs nothing: what it checks is the window (what it shows, its buttons, how it closes) and what
# pledge makes of each button. What a touch does after a button is the key holder's and is checked in the first approval
# (first-approval-on-a-mac.md); this run says where a touch would come. One record of it. The operator's, on a Mac, in a
# terminal of the logged-in session (not over ssh), from the root of the checkout:
#   sh crates/p-ledge/mac/hand-test/window-run.sh
#   sh crates/p-ledge/mac/hand-test/window-run.sh --steps 3,6
#   sh crates/p-ledge/mac/hand-test/window-run.sh --undo
# The record is for the commit the checkout is on, which the script finds and shows; it stops where tracked files differ from
# it. --steps runs only the named steps of 3 to 12, with the checkout, the builds and the look for leftovers around them: the
# record names what was not run. Steps 3 and 6 alone take about 2 minutes at the windows, after a build that needs nobody
# (an estimate).
# It needs the Command Line Tools (swiftc, make), cargo and perl, no identity, no profile and no network but what cargo needs
# for the crates it builds. The window runs from an unsigned build, in a directory of this run: the build/ of the checkout is
# not touched.
# Exit code: 0 every step that was run as expected or to see, or the undo is done; 1 a step differed, the run stopped or
# something is left; 2 it could not start.
#
# How it asks (ci/hand-test/README.md): where the person is to look at a window (steps 3, 6, 10 and 11), the script first
# names what to look at and waits for return. Then the window opens and stays up, for up to 10 minutes, while the script asks
# one thing at a time; "y" says it was so, anything else is written down as typed. What was typed before a question appeared
# is dropped. An answer that arrives after the window ended is a difference. Only after the questions does the script say what
# to press. In every other step it says what to press before the window opens, and a window nobody answers closes by itself
# after 2 minutes, which the step then reports as a difference.
#
# The steps, each with what it runs ($W is the window program, $V its drive, $A the tool of pledge's own code; all in this
# run's directory; "held" is a window that stays up while the script asks):
#   1  the checkout's commit, tracked files unchanged:   git rev-parse HEAD; git diff --quiet HEAD
#   2  the builds:  make -C $R/mac dialog dialog-drive;  cargo build -p p-ledge --example dialog-ask --target-dir $R/target
#   3  the question of a setup, shown by the window alone, held:   $V $W go-on --timeout 600000
#        asked: the terminal keeps the keyboard; the title; the six labels; the sentence; the two buttons; no new icon in the
#        Dock; the menu bar still names the terminal app
#        then press Go on to the touch:   showing, version 2; chose button 1: Go on to the touch
#   4  the same, press Decline:      declined
#   5  the same, close the window with the red button in its title bar:   closed by the person
#   6  the question about an unknown program:   $V $W admission
#        held; asked: the title; the three labels; the four buttons in their order; none cut
#        then press Admit generally:   chose button 2: Admit generally
#        a second window, press Block this program:   chose button 3: Block this program
#   7  nobody answers:   $V $W admission --timeout 5000      the window goes away by itself; closed at the deadline
#   8  pledge's own code asks the question of a setup in the window:   $A $W go-on
#        press Go on to the touch:   go on: the person went on to the touch (this is no yes)
#        press Decline:              go on: no
#   9  pledge's own code asks about an unknown program, which may be admitted generally:   $A $W admission --general
#        Admit once: admission: admit once;  Admit generally: admission: admit generally;  Block this program: admission: block;
#        Decline: admission: decline once
#  10  the same for a program that may not be admitted generally:   $A $W admission
#        held; asked: the buttons are Admit once, Block this program and Decline
#        then press Block this program: admission: block;  a second window, press Admit once: admission: admit once
#  11  a request, as before, held:   $A $W request
#        asked: Decline is the only button; the sentence      then press Decline: request: declined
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
  sh crates/p-ledge/mac/hand-test/window-run.sh [--steps LIST] [--commit COMMIT]
      builds the window and pledge's tool for it in a directory of this run, asks the questions of pledge through the window
      one after the other, and says what to look at and what to press. It makes no key, starts no pledge serve and keeps
      nothing but its record
  sh crates/p-ledge/mac/hand-test/window-run.sh --undo
      takes away what an earlier run left that this script made, and says what is still there
  --steps LIST      only these steps of 3 to 12, separated by commas, for example 3,6
  --commit COMMIT   stop unless this checkout is on that commit; without it the run is for the commit the checkout is on
  --target-dir DIR  cargo's build directory, for a script that calls this one; one of this run's own without it
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

# Where the answers are typed: the terminal. Only the test of this script (tests/window-run-test.sh) gives another.
TTY=${WINDOW_RUN_TTY:-/dev/tty}
MODE=run COMMIT='' ANY_OS=0 TARGET=''
ALL_STEPS='3 4 5 6 7 8 9 10 11 12'
SELECTED=$ALL_STEPS
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
    --steps)
      [ "$#" -ge 2 ] || refuse "--steps needs a list of steps, for example 3,6"
      named=" $(printf '%s' "$2" | tr ',' ' ') "
      for n in $named; do
        case " $ALL_STEPS " in *" $n "*) ;; *) refuse "--steps: there is no step $n to choose (3 to 12)" ;; esac
      done
      SELECTED=''
      for n in $ALL_STEPS; do case "$named" in *" $n "*) SELECTED="${SELECTED:+$SELECTED }$n" ;; esac; done
      [ -n "$SELECTED" ] || refuse "--steps names no step"
      shift 2 ;;
    --target-dir) [ "$#" -ge 2 ] || refuse "--target-dir needs a directory"; TARGET=$2; shift 2 ;;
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
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/window-run.sh --undo"
  for tool in git cargo make swiftc perl pgrep awk grep sed tr sleep date mktemp cp tee; do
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

STEP='' DIFF=0 DIFFS=0 RC=0 AT_MAC=0 GONE=0 HELD=''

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
  if [ "$DIFFS" = 0 ]; then say "every step as expected or to see"; else say "differences: $DIFFS"; fi
  if [ "$SELECTED" != "$ALL_STEPS" ]; then
    not_run=''
    for n in $ALL_STEPS; do case " $SELECTED " in *" $n "*) ;; *) not_run="$not_run $n" ;; esac; done
    say "run by choice: steps $SELECTED (with 1, 2 and 13). NOT RUN, this record says nothing of them: steps$not_run"
  fi
}

trap 'say "interrupted"; leave 1' INT TERM
trap '[ -z "$STEP" ] || { say "ended in step $STEP"; leave 1; }' EXIT

# drop_typed: takes away what was typed and not yet read, so that it is not taken for the next answer. On what is no
# terminal (the file of this script's test) it does nothing.
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }

# answer: one line typed at the terminal, into ANSWER and the record.
answer() {
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  printf 'answered: %s\n' "$ANSWER" >> "$RECORD"
}

# attend: once, before the first window that does not wait for return by itself: the build needs nobody.
attend() {
  [ "$AT_MAC" = 0 ] || return 0
  drop_typed
  printf 'Press return when you are at the Mac: a window opens. '
  read -r _ <&3 || stop "no answer at the terminal"
  AT_MAC=1
}

# press WHAT LINE: says what to press, then runs LINE, which opens the window and ends when the person has pressed.
press() {
  attend
  say "NOW: $1"
  run "$2"
}

# up: the held window has not ended. What opened it writes $WORK/rc when it ends.
up() { [ ! -e "$WORK/rc" ]; }

# hold LINE: after what to look at was said, waits for return, then starts LINE, which opens a window, and leaves it up.
hold() {
  say "Put this terminal at one side of the screen: the window comes up in the middle."
  drop_typed
  printf 'Read what to look at above. Then press return here and do not click anywhere: the window opens. '
  read -r _ <&3 || stop "no answer at the terminal"
  AT_MAC=1 GONE=0
  say "+ $1"
  rm -f "$WORK/rc"
  : > "$WORK/out"
  { ( eval "$1" ) < /dev/null > "$WORK/out" 2>&1; echo "$?" > "$WORK/rc"; } &
  HELD=$!
  sleep 1
}

# judge QUESTION WHAT_AN_END_MEANS: the answer counts only if the window was still up when it arrived. Once the window is
# gone nothing more is asked about it.
judge() {
  if ! up; then GONE=1; differ "$2: $1 -- answered: $ANSWER"
  elif [ "$ANSWER" != y ]; then differ "$1 -- answered: $ANSWER"
  fi
}

# keyboard: the first question about a held window, before the person has had a reason to click: an answer that arrives
# while the window is up shows that the terminal kept the keyboard.
keyboard() {
  q="Does the terminal still have the keyboard?"
  printf '%s\n' "$q" >> "$RECORD"
  drop_typed
  printf '%s\nWait for the window. Then, without clicking anywhere, type y and return here.\nIf nothing appears here as you type, press Decline in the window, click here and press return: ' "$q"
  answer
  judge "$q" "the window took the keyboard, or ended by itself"
}

# look QUESTION: one thing about the held window.
look() {
  [ "$GONE" = 0 ] || return 0
  printf '%s\n' "$1" >> "$RECORD"
  drop_typed
  printf '%s\nType y if so, otherwise what you see, then return: ' "$1"
  answer
  judge "$1" "the window ended before the answer"
}

# release WHAT: says what to press, waits for the held window to end and shows what it said.
release() {
  if up; then say "NOW: $1"; else say "the window is gone: there is nothing to press"; fi
  wait "$HELD"
  say "$(cat "$WORK/out")"
  RC=$(cat "$WORK/rc")
  say "(exit $RC)"
}

# -- 3 to 5 the question of a setup, by the window alone -----------------------------------------------------------------------
s_3() {
  begin 3 "the question of a setup: the window alone"
  say "A window opens and stays up while the questions come here. Look at:"
  say "  1  its title, in bold: \"set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection\""
  say "  2  six small labels, each with its value below it, in this order: site, person, broker, TLS root, approvals CA, SSH CA"
  say "  3  the sentence: \"The key holder approves at the Mac's own Touch ID prompt. A button here is only a step before it, or declines.\""
  say "  4  two buttons: Go on to the touch, and Decline at the right edge"
  say "You are asked about the Dock and the menu bar too. At the end you press Go on to the touch."
  hold "$V $W go-on --timeout 600000"
  keyboard
  look "Is the title the one at 1, in bold?"
  look "Are the six labels as at 2, each with its value below it?"
  look "Is the sentence the one at 3?"
  look "Are the buttons as at 4?"
  look "Is the Dock without a new icon?"
  look "Does the menu bar still name the terminal app?"
  release "in the window, press Go on to the touch."
  expect "showing, version 2"; expect "chose button 1: Go on to the touch"
  finish
}

s_4() {
  begin 4 "the same, Decline"
  press "in the window that opens, press Decline." "$V $W go-on --timeout 120000"
  expect "declined"
  finish
}

s_5() {
  begin 5 "the same, the window closed with the red button"
  press "in the window that opens, close it with the red button in its title bar." "$V $W go-on --timeout 120000"
  expect "closed by the person"
  finish
}

# -- 6 the question about an unknown program, by the window alone -----------------------------------------------------------
s_6() {
  begin 6 "the question about an unknown program: the window alone"
  say "A window opens and stays up while the questions come here. Look at:"
  say "  1  its title: \"an unknown program asks to use your SSH key\""
  say "  2  three labels in this order: program, what, namespace"
  say "  3  four buttons in this order, in a row or one under the other: Admit once, Admit generally, Block this program, Decline (last, at the right edge)"
  say "  4  whether any button's label is cut"
  say "At the end you press Admit generally. A second window follows, where you press Block this program."
  hold "$V $W admission --timeout 600000"
  look "Is the title the one at 1?"
  look "Are the labels as at 2?"
  look "Are the buttons as at 3?"
  look "Is every button's label whole, none cut?"
  release "in the window, press Admit generally."
  expect "chose button 2: Admit generally"
  press "in the window that opens, press Block this program." "$V $W admission --timeout 120000"
  expect "chose button 3: Block this program"
  finish
}

# -- 7 nobody answers ----------------------------------------------------------------------------------------------------------------
s_7() {
  begin 7 "nobody answers"
  attend
  say "NOW: touch nothing: the window goes away by itself after 5 seconds."
  run "$V $W admission --timeout 5000"
  expect "closed at the deadline"
  finish
}

# -- 8 pledge's own code, the question of a setup ------------------------------------------------------------------------------
s_8() {
  begin 8 "pledge's own code asks the question of a setup in the window"
  press "in the window that opens, press Go on to the touch." "$A $W go-on"
  expect "go on: the person went on to the touch (this is no yes)"
  press "in the window that opens, press Decline." "$A $W go-on"
  expect "go on: no"
  finish
}

# -- 9 pledge's own code, an unknown program that may be admitted generally ---------------------------------------------------
s_9() {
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
}

# -- 10 and one that may not -------------------------------------------------------------------------------------------------------
s_10() {
  begin 10 "the same for a program that may not be admitted generally"
  say "A window opens and stays up while the question comes here. Look at:"
  say "  1  its buttons: Admit once, Block this program, Decline, and no Admit generally"
  say "At the end you press Block this program. A second window follows, where you press Admit once."
  hold "$A $W admission --timeout 600000"
  look "Are the buttons exactly Admit once, Block this program and Decline?"
  release "in the window, press Block this program."
  expect "admission: block"
  press "in the window that opens, press Admit once." "$A $W admission"
  expect "admission: admit once"
  finish
}

# -- 11 a request ------------------------------------------------------------------------------------------------------------------
s_11() {
  begin 11 "a request, as before"
  say "A window opens and stays up while the questions come here. Look at:"
  say "  1  its buttons: Decline and no other"
  say "  2  the sentence: \"The key holder approves at the Mac's own Touch ID prompt. The button here only declines.\""
  say "At the end you press Decline."
  hold "$A $W request --timeout 600000"
  look "Is Decline the only button?"
  look "Is the sentence the one at 2?"
  release "in the window, press Decline."
  expect "request: declined"
  finish
}

# -- 12 the question is no longer wanted -------------------------------------------------------------------------------------------
s_12() {
  begin 12 "the question is no longer wanted"
  attend
  say "NOW: touch nothing: pledge takes the question back after 3 seconds and the window goes away by itself."
  run "$A $W go-on --cancel-after 3000"
  expect "the question was no longer wanted"
  finish
}

# -- 1 the checkout ------------------------------------------------------------------------------------------------------------
save
begin 1 "the checkout's commit, tracked files unchanged"
run "git -C $ROOT rev-parse HEAD"; must
HEAD_COMMIT=$(tr -d '\n' < "$WORK/out" | awk '{ print $1 }')
say "this record is for the commit $HEAD_COMMIT"
if [ -n "$COMMIT" ]; then
  WANT=$(git -C "$ROOT" rev-parse --verify "$COMMIT^{commit}" 2> /dev/null) || stop "this checkout has no commit $COMMIT"
  [ "$HEAD_COMMIT" = "$WANT" ] || differ "this checkout is on $HEAD_COMMIT, not on $WANT"
fi
run "git -C $ROOT diff --quiet HEAD"
[ "$RC" = 0 ] || differ "tracked files of the checkout are changed: the result would not be for the commit"
finish
[ "$DIFFS" = 0 ] || stop "the checkout is not the commit to check"

# -- 2 the builds ------------------------------------------------------------------------------------------------------------------
begin 2 "the builds"
say "The builds need nobody: the script waits for return before the first window."
[ "$SELECTED" != "3 6" ] || say "Then steps 3 and 6: about 2 minutes at the windows (an estimate)."
# The Makefile builds into build/ of the directory it is in: a copy of the sources, so that the checkout's own build/ stays as it is.
mkdir -p "$R/mac" || stop "cannot make $R/mac"
cp -R "$MAC/src" "$MAC/dialog" "$MAC/tools" "$MAC/Makefile" "$R/mac/" || stop "cannot copy the sources"
run "make -C $R/mac dialog dialog-drive"; must
W=$R/mac/build/pledge-dialog
V=$R/mac/build/pledge-dialog-drive
[ -x "$W" ] && [ -x "$V" ] || stop "the build made no $W or no $V"
[ -n "$TARGET" ] || TARGET=$R/target
run "cd $ROOT && cargo build -p p-ledge --example dialog-ask --target-dir $TARGET"; must
A=$TARGET/debug/examples/dialog-ask
[ -x "$A" ] || stop "the build made no $A"
finish

# -- 3 to 12, all of them or the ones named --------------------------------------------------------------------------------------
for n in $SELECTED; do "s_$n"; done

# -- 13 what is left ---------------------------------------------------------------------------------------------------------------
begin 13 "nothing of the run is left"
LEFT=$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)
[ -z "$LEFT" ] || differ "processes of the run are still there: $(echo $LEFT)"
finish

summary
if [ "$DIFFS" = 0 ]; then leave 0; else leave 1; fi
