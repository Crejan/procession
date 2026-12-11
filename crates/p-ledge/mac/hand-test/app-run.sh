#!/bin/sh
# The operator's hand check of pledge's app on a Mac, as one run: it builds the app and the checks of the front ends with
# the Mac's own swift and pledge with cargo, runs front-checks, starts a pledge of the checkout with directories of this run
# and the app against it (--socket-dir), and asks the person only what needs eyes. What a button did, the script reads from
# that pledge itself. It never reaches the person's own pledge, state or keys, signs nothing, and keeps nothing but its
# record. It overwrites the clipboard (step 7). The operator's, on a Mac, in a terminal of the logged-in session (not over
# ssh), from the root of the checkout; at a release candidate it is a part of the one session (ci/hand-test/session.sh):
#   sh crates/p-ledge/mac/hand-test/app-run.sh
#   sh crates/p-ledge/mac/hand-test/app-run.sh --phase build     steps 1 to 3 and 15: needs nobody
#   sh crates/p-ledge/mac/hand-test/app-run.sh --phase look      steps 1, 2 and 4 to 15: about 6 minutes (an estimate)
#   sh crates/p-ledge/mac/hand-test/app-run.sh --undo
# The record is for the commit the checkout is on; the script stops where tracked files differ from it.
# It needs swift with SwiftPM and a macOS SDK that has SwiftUI (mac/apps/README.md), cargo, perl, pbcopy and pbpaste; no
# identity, no profile and no network but what cargo needs for the crates it builds. The app is the bundle that
# mac/apps/bundle.sh makes, unsigned, started by its program and not by LaunchServices, and the pledge is the development
# form: keys in files, its questions on its standard input, where this script answers them.
# Exit code: 0 every step that was run as expected or to see, or the undo is done; 1 a step differed, the run stopped or
# something is left; 2 it could not start.
#
# The steps ($W is this run's directory; the pledge's state and sockets are $W/state and $W/run):
#    1  the checkout's commit, tracked files unchanged
#    2  swift build of mac/apps and cargo build of pledge; the app's bundle in $W
#    3  front-checks against a pledge of its own: no failure, nothing skipped but the checks of preserve, which a Mac's
#       front-checks never runs
#    4  the pledge of this run, with a shared key, a delegation and two blocked programs
#    5  the app starts: the key symbol in the menu bar and its menu, the window, no icon in the Dock        (eyes)
#    6  the four panes show what that pledge holds                                                          (eyes)
#    7  Copy public key: the clipboard holds the shared key's public line                       (the script compares)
#    8  Retire asks in the app first; after Cancel pledge was asked nothing and the key is there
#    9  Retire confirmed: the key stays until pledge's own question is answered; the app says it waits
#   10  Withdraw asks in the app first; after Cancel the delegation is active; confirmed it is withdrawn
#   11  Admit waits for pledge's own question; answered, the program is admitted
#   12  Forget of a block waits for pledge's own question; answered, the rule is gone
#   13  closing the window keeps the app; Open window brings the window back                                  (eyes)
#   14  Quit ends the app
#   15  nothing of the run is left
# pledge closes a question that nobody answers after 60 seconds. In steps 9, 11 and 12 the script holds the question open
# while it asks what the window shows: answer within that minute.
# WHAT THIS DOES NOT SHOW: the signed app of the package, or that a release's pledge lets it in on control.sock (this
# pledge lets in every program of the user; package-run.sh --phase app is for that); the app started from /Applications or at login; a presence prompt of the key
# holder; VoiceOver. The looks are valid for the commit the record names.
set -u
umask 022
LC_ALL=C
export LC_ALL
unset CARGO_TARGET_DIR XDG_RUNTIME_DIR

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
APPS=$ROOT/mac/apps
ONE=/usr/bin/example-one
TWO=/usr/bin/example-two
. "$HERE/found.sh" || exit 2
# How long the script waits for what a press of the person does.
PATIENCE=$HANG_GUARD

usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/app-run.sh [--phase build|look]
      builds pledge's app and pledge, runs the front ends' checks, and shows the app against a pledge of this run. With
      --phase, the part that needs nobody or the part with the person
  sh crates/p-ledge/mac/hand-test/app-run.sh --undo
      takes away what an earlier run left that this script made, and says what is still there
  --target-dir DIR  the build directory, for a script that calls this one; one of this run's own without it
  --any-os          for the test of this script: run on a machine that is no Mac
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

# Where the answers are typed: the terminal. Only the test of this script (tests/app-run-test.sh) gives another, and
# another place than /tmp for the run's directory, whose path has to stay short for the sockets.
TTY=${APP_RUN_TTY:-/dev/tty}
BASE=${APP_RUN_BASE:-/tmp}
MODE=run PHASE=all ANY_OS=0 TARGET=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --phase) [ "$#" -ge 2 ] || refuse "--phase needs build or look"; PHASE=$2; shift 2 ;;
    --target-dir) [ "$#" -ge 2 ] || refuse "--target-dir needs a directory"; TARGET=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done
case "$PHASE" in
  all) STEPS="1 2 3 4 5 6 7 8 9 10 11 12 13 14" ;;
  build) STEPS="1 2 3" ;;
  look) STEPS="1 2 4 5 6 7 8 9 10 11 12 13 14" ;;
  *) refuse "--phase is build or look" ;;
esac
case "$TARGET" in ''|/*) ;; *) TARGET=$PWD/$TARGET ;; esac

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
[ -n "${HOME:-}" ] || refuse "HOME is not set"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/pledge-app.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

if [ "$MODE" = run ]; then
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/app-run.sh --undo"
  for tool in git swift cargo perl pgrep mkfifo awk grep sed tr sleep date mktemp cp tee; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed (mac/apps/README.md says what the Mac needs)"
  done
  if [ "$PHASE" != build ]; then
    for tool in pbcopy pbpaste; do command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"; done
    ( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
    [ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] || [ "$ANY_OS" = 1 ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
    ! pgrep -f 'pledge.app/Contents/MacOS/pledge-app' > /dev/null 2>&1 || refuse "pledge's app is running: quit it first (the key symbol in the menu bar, Quit)"
    # Opened once, so that each answer is the next line, whether it is a terminal or the file of a test.
    exec 3< "$TTY" || refuse "cannot read $TTY"
  fi
fi

RECORD=$RECORDS/pledge-app-$(date -u +%Y%m%dT%H%M%SZ)-$$.log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }

# undo: ends a process of an earlier run and removes its directory, and says what is still there.
undo() {
  [ -f "$STATE" ] || { say "no earlier run left a state file"; return 0; }
  old=$(sed -n 's/^R=//p' "$STATE")
  case "$old" in *..*) old='' ;; "${BASE%/}"/pa.??????) ;; *) old='' ;; esac
  [ -n "$old" ] || { say "the state file names a directory this script did not make: $STATE"; return 1; }
  pids=$(pgrep -f "$old/" 2> /dev/null || true)
  [ -z "$pids" ] || { say "ending: $(echo $pids)"; kill $pids 2> /dev/null; sleep 1; }
  rm -rf "${old:?}"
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
  say "the record: $RECORD"
  exit "$rc"
fi

# Short, since the sockets under it have a longest path.
W=$(mktemp -d "${BASE%/}/pa.XXXXXX") || refuse "cannot make a directory under $BASE"
printf 'R=%s\n' "$W" > "$STATE" || refuse "cannot write $STATE"
chmod 700 "$W" && mkdir "$W/bin" "$W/state" "$W/run" "$W/home" && chmod 700 "$W/state" "$W/run" || refuse "cannot make the directories under $W"
[ -n "$TARGET" ] || TARGET=$W/target
: > "$W/verdicts"
: > "$W/serve.out"

STEP='' DIFF=0 DIFFS=0 RC=0 SERVE_PID='' APP_PID='' ENDING=0 ASKED=0

# end_all: ends what this run started and every process whose command names this run's directory.
end_all() {
  [ -z "$APP_PID" ] || kill "$APP_PID" 2> /dev/null
  [ -z "$SERVE_PID" ] || kill "$SERVE_PID" 2> /dev/null
  APP_PID='' SERVE_PID=''
  pids=$(pgrep -f "$W/" 2> /dev/null | grep -vx "$$" || true)
  [ -z "$pids" ] || { kill $pids 2> /dev/null; sleep 1; }
  wait 2> /dev/null
}

# step_15: nothing of the run is left: the app, pledge, the directory. It runs at every end.
step_15() {
  STEP=15 DIFF=0
  say ""
  say "== step 15: nothing of the run is left"
  end_all
  left=$(pgrep -f "$W/" 2> /dev/null | grep -vx "$$" || true)
  rm -rf "${W:?}" 2> /dev/null
  if [ -z "$left" ] && [ ! -e "$W" ]; then rm -f "$STATE"; say "as expected"; VERDICT15="15: as expected"
  else
    DIFFS=$((DIFFS + 1)); VERDICT15="15: differs: STILL THERE"
    say "differs: STILL THERE: $W or a process under it: sh crates/p-ledge/mac/hand-test/app-run.sh --undo"
  fi
  STEP=''
}

# close_run: step 15, the summary, and the record's path as the last line.
close_run() {
  ENDING=1
  verdicts=$(cat "$W/verdicts" 2> /dev/null)
  step_15
  say ""
  say "== summary, step by step"
  printf '%s\n%s\n' "$verdicts" "$VERDICT15" | grep -v '^$' | while IFS= read -r line; do say "$line"; done
  if [ "$DIFFS" = 0 ]; then say "every step as expected or to see"; else say "differences: $DIFFS"; fi
  say "the record, to send back:"
  say "$RECORD"
  trap - EXIT
  if [ "$DIFFS" = 0 ]; then exit 0; fi
  exit 1
}

begin() { STEP=$1; DIFF=0; say ""; say "== step $1: $2"; }
differ() { DIFF=1; DIFFS=$((DIFFS + 1)); say "differs: $*"; printf '%s: differs: %s\n' "$STEP" "$*" >> "$W/verdicts"; }
finish() {
  if [ "$DIFF" = 0 ]; then say "as expected"; echo "$STEP: as expected" >> "$W/verdicts"; fi
  STEP=''
}
stop() {
  say "STOP: $*"
  DIFFS=$((DIFFS + 1))
  printf '%s: STOP: %s\n' "${STEP:-0}" "$*" >> "$W/verdicts"
  close_run
}

trap '[ "$ENDING" = 1 ] || { trap "" HUP INT TERM; stop "interrupted"; }' HUP INT TERM
trap '[ "$ENDING" = 1 ] || stop "the script ended by itself, which is its fault"' EXIT

# run LINE: shows it and runs it as the shell reads it; RC is its status, what it printed is in $W/out and the record.
run() {
  say "+ $1"
  : > "$W/out"
  echo 255 > "$W/rc"
  { ( eval "$1" ) < /dev/null 2>&1; echo "$?" > "$W/rc"; } | tee -a "$RECORD" "$W/out"
  RC=$(cat "$W/rc")
  say "(exit $RC)"
}

# -- what the person is asked ----------------------------------------------------------------------------------------------------
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }
answer() {
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  printf 'answered: %s\n' "$ANSWER" >> "$RECORD"
}
# look QUESTION: one thing the person sees; anything but y is a difference.
look() {
  printf '%s\n' "$1" >> "$RECORD"
  drop_typed
  printf '%s\nType y if so, otherwise what you see, then return: ' "$1"
  answer
  [ "$ANSWER" = y ] || differ "$1 -- answered: $ANSWER"
}
# now WORDS: what the person is to do in the app.
now() { say "NOW: $*"; }

# -- the pledge of this run ------------------------------------------------------------------------------------------------------
# p ARGUMENTS...: pledge's command line against the pledge of this run, never another.
p() { HOME=$W/home TMPDIR=$W "$W/bin/pledge" "$@" --state-dir "$W/state" --socket-dir "$W/run" 4>&-; }
questions() { grep -o 'Allow? \[y/N\]' "$W/serve.out" | wc -l | tr -d ' '; }
last_question() { grep -B 1 'Allow? \[y/N\]' "$W/serve.out" | grep -v '^Allow?' | grep -v '^--$' | tail -n 1; }
# until_true SECONDS COMMAND: whether COMMAND succeeds within that time. In a subshell: a signal taken meanwhile would
# otherwise run its trap with the output still turned away.
until_true() {
  n=0
  until ( eval "$2" ) > /dev/null 2>&1; do
    [ "$n" -lt "$1" ] || return 1
    sleep 1; n=$((n + 1))
  done
}
yes_to_pledge() { say "the script answers pledge's question: yes"; printf 'yes\n' >&4; ASKED=$((ASKED + 1)); }
# seed ARGUMENTS...: a command that makes pledge ask, answered here.
seed() {
  p "$@" > "$W/seed.out" 2>&1 &
  seeding=$!
  until_true "$HANG_GUARD" '[ "$(questions)" -gt "$ASKED" ]' || stop "pledge did not ask for: $*: $(tail -n 3 "$W/seed.out")"
  printf 'yes\n' >&4; ASKED=$((ASKED + 1))
  wait "$seeding" || stop "pledge $* failed: $(tail -n 3 "$W/seed.out")"
}
# What pledge holds, read from it.
shared_there() { p keys list | grep -q "^shared  *$SHARED "; }
program_is() { p programs list | awk -v want="$1" '$2 == want { print $1; found = 1 } END { if (!found) print "none" }'; }
delegation_is() { p agents list | awk -v id="$DELEGATION" '$2 == id { print $1 }'; }

app_runs() { kill -0 "$APP_PID" 2> /dev/null; }
need_app() { app_runs || stop "the app is not running any more: $(tail -n 5 "$W/app.out" 2> /dev/null)"; }

# asked_by_pledge ABOUT: whether pledge asks, within the time a press takes, and about that. Where it does, the question is
# left open.
asked_by_pledge() {
  until_true "$PATIENCE" '[ "$(questions)" -gt "$ASKED" ]' || { differ "pledge was not asked within $PATIENCE seconds"; return 1; }
  say "pledge asks: $(last_question | sed 's/^ *//')"
  last_question | grep -qF -- "$1" || differ "pledge's question is not about $1"
}
# waits_line WORDS: the person reads the app's line while pledge's question is open.
waits_line() {
  look "Within a minute: does the window show a line that begins \"$1\" and says \"waiting for pledge. Where it asks you, answer there.\"?"
}

# -- the steps -----------------------------------------------------------------------------------------------------------------
s_1() {
  begin 1 "the checkout's commit, tracked files unchanged"
  run "git -C '$ROOT' rev-parse HEAD"
  run "git -C '$ROOT' status --porcelain --untracked-files=no"
  [ "$RC" = 0 ] && [ ! -s "$W/out" ] || stop "tracked files of the checkout are changed: the run is for a commit"
  finish
}
s_2() {
  begin 2 "the builds"
  say "Nobody is needed for this step; the first build takes several minutes."
  command -v swift > /dev/null 2>&1 && say "$(swift --version 2> /dev/null | sed -n 1p)"
  swiftb="swift build --package-path '$APPS' --scratch-path '$TARGET/swift-apps' -c release"
  run "$swiftb"
  if [ "$RC" != 0 ]; then
    say "The app or its checks did not compile. The compiler's errors, each with its file and line:"
    sed "s|$ROOT/||g" "$W/out" | grep -E '(^|: )(fatal )?error:' | awk '!seen[$0]++' | head -n 40 > "$W/errors"
    while IFS= read -r line; do say "  $line"; done < "$W/errors"
    stop "swift build of mac/apps failed; what the Mac needs: mac/apps/README.md"
  fi
  BIN=$(eval "$swiftb --show-bin-path" 2> /dev/null) || stop "swift does not say where it built"
  run "cargo build --manifest-path '$ROOT/Cargo.toml' -p p-ledge --bin pledge --target-dir '$TARGET'"
  [ "$RC" = 0 ] || stop "cargo build of pledge failed"
  cp "$TARGET/debug/pledge" "$W/bin/pledge" || stop "no pledge was built"
  run "sh '$APPS/bundle.sh' pledge '$BIN/pledge-app' '$W'"
  [ "$RC" = 0 ] || stop "the app's bundle was not made"
  finish
}
s_3() {
  begin 3 "the checks of the front ends against a pledge of their own"
  run "TMPDIR='$W' '$BIN/front-checks' --pledge '$W/bin/pledge'"
  [ "$RC" = 0 ] && grep -q ' 0 failures$' "$W/out" || differ "front-checks failed (exit $RC): $(grep -E '^FAIL|failures$' "$W/out" | tail -n 3 | tr '\n' ' ')"
  # On a Mac front-checks always says that it does not run the checks against preserve; only that line may stand.
  grep '^SKIPPED' "$W/out" | grep -vxF "SKIPPED the checks against a real preserve serve: a Mac's preserve takes no local target" > "$W/skipped"
  [ ! -s "$W/skipped" ] || differ "front-checks skipped something: $(head -n 1 "$W/skipped")"
  finish
}
s_4() {
  begin 4 "the pledge of this run, with something to show"
  printf '{"person":"tester"}\n' > "$W/state/config.json" && chmod 600 "$W/state/config.json" || stop "cannot write the settings"
  mkfifo "$W/answers" && exec 4<> "$W/answers" || stop "cannot make the pipe for pledge's questions"
  HOME=$W/home TMPDIR=$W "$W/bin/pledge" serve --state-dir "$W/state" --socket-dir "$W/run" < "$W/answers" > "$W/serve.out" 2>&1 4>&- &
  SERVE_PID=$!
  until_true "$HANG_GUARD" 'grep -q "^pledge: serving" "$W/serve.out"' || stop "pledge serve did not start: $(tail -n 3 "$W/serve.out")"
  seed keys create shared
  seed keys create delegation
  seed agents start --groups admins --service mac.example/probe=http://127.0.0.1:8443/mcp --output "$W/agent-bundle"
  p programs block "$ONE" > /dev/null 2>&1 && p programs block "$TWO" > /dev/null 2>&1 || stop "pledge did not block the two programs"
  SHARED=$(p keys list | awk '$1 == "shared" { print $2; exit }')
  PUBLIC=$(p keys list | sed -n "s|^shared  *$SHARED  ||p")
  DELEGATION=$(p agents list | awk '$1 == "active" { print $2; exit }')
  { [ -n "$SHARED" ] && [ -n "$PUBLIC" ] && [ -n "$DELEGATION" ]; } || stop "pledge does not list the key and the delegation"
  [ "$(program_is "$ONE") $(program_is "$TWO")" = "blocked blocked" ] || stop "pledge does not list the two blocked programs"
  say "the shared key $SHARED, the delegation $DELEGATION, blocked $ONE and $TWO"
  finish
}
s_5() {
  begin 5 "the app starts"
  say "You are needed from here, about 6 minutes. Keep this terminal beside the window."
  drop_typed
  printf 'Press return when you are at the Mac: the app starts. '
  read -r _ <&3 || stop "no answer at the terminal"
  say "+ $W/pledge.app/Contents/MacOS/pledge-app --socket-dir $W/run &"
  "$W/pledge.app/Contents/MacOS/pledge-app" --socket-dir "$W/run" < /dev/null > "$W/app.out" 2>&1 3<&- 4>&- &
  APP_PID=$!
  sleep 3
  need_app
  look "Is a window titled pledge open, with a yellow line that says this pledge protects nothing?"
  look "Is there a key symbol at the right of the menu bar, and no icon of pledge in the Dock?"
  now "click the key symbol, read its menu, then close the menu without choosing anything"
  look "Did the menu show: pledge is running, Read again, Open window, Quit?"
  need_app
  finish
}
s_6() {
  begin 6 "the four panes"
  look "Does the side bar of the window show four panes: Keys, Programs, Delegations, Record?"
  now "choose Keys"
  look "Two keys, one with Purpose shared and one with Purpose delegation, each with its Fingerprint, nothing cut off? The shared one's is $SHARED"
  now "choose Programs"
  look "Two programs, $ONE and $TWO, each blocked, each with Admit and Forget and without Block?"
  now "choose Delegations"
  look "One delegation: Person tester, Group admins, State active, with a button Withdraw?"
  now "choose Record"
  look "A list of entries, the newest first, each with a time, a number and a sentence?"
  need_app
  finish
}
s_7() {
  begin 7 "Copy public key"
  say "This overwrites your clipboard."
  printf 'app-run marker' | pbcopy || stop "pbcopy failed"
  now "choose Keys and press Copy public key on the key with Purpose shared"
  drop_typed
  printf 'Then press return here: '
  answer
  if until_true "$HANG_GUARD" '[ "$(pbpaste)" = "$PUBLIC" ]'; then say "the clipboard holds the shared key's public line"
  elif [ "$(pbpaste 2> /dev/null)" = "app-run marker" ]; then differ "nothing was copied"
  else differ "the clipboard holds something else than the shared key's public line (it is not written down)"
  fi
  need_app
  finish
}
s_8() {
  begin 8 "Retire asks in the app first, and Cancel does nothing"
  now "on the key with Purpose shared press Retire; in the alert that comes, press Cancel"
  look "Did an alert \"Retire this key?\" come, with Retire and Cancel, and is it gone after Cancel?"
  sleep 2
  [ "$(questions)" = "$ASKED" ] || differ "pledge was asked although the alert was cancelled"
  shared_there || differ "the shared key is gone although the alert was cancelled"
  need_app
  finish
}
s_9() {
  begin 9 "Retire confirmed waits for pledge's own question"
  now "press Retire on the shared key again, and in the alert confirm with Retire"
  if asked_by_pledge "retire the key"; then
    shared_there || differ "the key is gone before pledge's question was answered"
    waits_line "Retire the key"
    yes_to_pledge
    until_true "$HANG_GUARD" '! shared_there' || differ "the key is still there after the yes (a question left over a minute is closed)"
    look "Is the shared key gone from Keys, and the waiting line with it?"
  fi
  ASKED=$(questions)
  need_app
  finish
}
s_10() {
  begin 10 "Withdraw asks in the app first"
  now "choose Delegations, press Withdraw; in the alert that comes, press Cancel"
  look "Did an alert \"Withdraw this delegation?\" come, with Withdraw and Cancel?"
  sleep 2
  [ "$(delegation_is)" = active ] || differ "the delegation is $(delegation_is) although the alert was cancelled"
  now "press Withdraw again, and in the alert confirm with Withdraw"
  until_true "$PATIENCE" '[ "$(delegation_is)" = withdrawn ]' || differ "the delegation was not withdrawn within $PATIENCE seconds: it is $(delegation_is)"
  [ "$(questions)" = "$ASKED" ] || differ "pledge asked about a withdrawal, which only narrows"
  ASKED=$(questions)
  look "Does the delegation now say State withdrawn, without a button Withdraw?"
  need_app
  finish
}
s_11() {
  begin 11 "Admit waits for pledge's own question"
  now "choose Programs and press Admit on $ONE"
  if asked_by_pledge "$ONE"; then
    [ "$(program_is "$ONE")" = blocked ] || differ "the program is $(program_is "$ONE") before pledge's question was answered"
    waits_line "Admit $ONE"
    yes_to_pledge
    until_true "$HANG_GUARD" '[ "$(program_is "$ONE")" = admitted ]' || differ "the program is $(program_is "$ONE") after the yes (a question left over a minute is closed)"
    look "Does $ONE now say admitted?"
  fi
  ASKED=$(questions)
  need_app
  finish
}
s_12() {
  begin 12 "Forget of a block waits for pledge's own question"
  now "press Forget on $TWO"
  if asked_by_pledge "$TWO"; then
    [ "$(program_is "$TWO")" = blocked ] || differ "the block is gone before pledge's question was answered"
    waits_line "Forget the rule for $TWO"
    yes_to_pledge
    until_true "$HANG_GUARD" '[ "$(program_is "$TWO")" = none ]' || differ "$TWO is still $(program_is "$TWO") after the yes (a question left over a minute is closed)"
    look "Is $TWO gone from Programs?"
  fi
  ASKED=$(questions)
  need_app
  finish
}
s_13() {
  begin 13 "closing the window keeps the app"
  now "close the window with the red button in its title bar"
  look "Is the window gone and the key symbol still in the menu bar?"
  need_app
  now "click the key symbol and choose Open window"
  look "Did the window come back, in front?"
  need_app
  finish
}
s_14() {
  begin 14 "Quit ends the app"
  now "click the key symbol and choose Quit"
  if until_true "$PATIENCE" '! app_runs'; then APP_PID=''; say "the app has ended"
  else differ "the app still runs after $PATIENCE seconds"
  fi
  look "Is the key symbol gone from the menu bar?"
  finish
}

# -- the run ---------------------------------------------------------------------------------------------------------------------
say "the hand check of pledge's app"
say "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
say "part: $PHASE"
say "this record is for the commit $(git -C "$ROOT" rev-parse HEAD 2> /dev/null)"
if command -v sw_vers > /dev/null 2>&1; then say "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"; fi
[ "$ANY_OS" = 0 ] || say "NOT SHOWN ON A MAC: --any-os was given; this record shows nothing of one"
for n in $STEPS; do "s_$n"; done
close_run
