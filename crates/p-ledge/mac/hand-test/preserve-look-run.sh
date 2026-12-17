#!/bin/sh
# The look at preserve's window from a checkout, on the operator's Mac, as one run: it builds preserve's app from the
# checkout once and opens it once against the preserve serve of the launch agent that runs on this Mac. It says what the
# window should show and asks one question: the side bar with Backup, Snapshots, Jobs, Repository and Setup, still there
# after ten seconds, and a click on each pane shows its content. Where the answer is y the run is done. Where it is not y
# it takes a sample of the app and its log lines, and opens the app once more, against a directory in which no preserve
# answers: the window then has a notice and no other change from the connection, which tells whether the notice alone
# empties the side bar (the one other candidate for the blank window of preserve.app). It exists for that blank window.
# The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), from the root of the checkout:
#   sh crates/p-ledge/mac/hand-test/preserve-look-run.sh
#   sh crates/p-ledge/mac/hand-test/preserve-look-run.sh --undo
# It needs swift with SwiftPM and a macOS SDK that has SwiftUI, and iconutil for the app's icon (mac/apps/README.md); no identity, no network, no value.
# Its app is the bundle that mac/apps/bundle.sh makes, unsigned, started by its program as app-run.sh starts pledge's.
# preserve serve lets in every program of the user (p_ermit::peer, Policy::OwnUser), so the unsigned app is connected as the
# installed one is. pledge lets in only the signed app, so the Setup pane says in its first step that pledge did not answer
# this app: that is expected here and has nothing to do with the window.
# It leaves alone: /Applications/preserve.app, the launch agents, the keychain, every state of pledge and preserve (the app
# only reads). It writes: a directory of its own under /tmp, which it removes with the build in it, and its record and the
# files of a sample and a log under ~/procession-archives/hand-checks.
# The installed preserve.app must not run (the drive symbol in the menu bar, Quit): two windows of that name would be one too
# many to tell apart.
# The build takes several minutes the first time (not measured; the release build of the two apps takes about that);
# the look about a minute (two where the first is not y). About 5 minutes of a person after the build.
# Exit code: 0 the run is done (read the RESULT line: it is the answer), 1 the run stopped or something is left, 2 it could
# not start.
set -u
umask 022
LC_ALL=C
export LC_ALL
unset CARGO_TARGET_DIR XDG_RUNTIME_DIR

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
APPS=$ROOT/mac/apps

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

TTY=${LOOK_RUN_TTY:-/dev/tty}
BASE=${LOOK_RUN_BASE:-/tmp}
MODE=run ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --undo) MODE=undo; shift ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) sed -n 2,8p "$0"; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
[ -n "${HOME:-}" ] || refuse "HOME is not set"
[ -z "${GC_SESSION_ID:-}${GC_SESSION_NAME:-}" ] || refuse "this is a hand check of a person, and this is an agent's session"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/preserve-look.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

if [ "$MODE" = run ]; then
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/preserve-look-run.sh --undo"
  for tool in git swift iconutil pgrep awk grep sed tr sleep date mktemp cp perl sample log; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed (mac/apps/README.md says what the Mac needs)"
  done
  ( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
  [ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] || [ "$ANY_OS" = 1 ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
  ! pgrep -f 'preserve.app/Contents/MacOS/preserve-app' > /dev/null 2>&1 \
    || refuse "preserve's app is running: quit it first (the drive symbol in the menu bar, Quit)"
  SOCKET="$HOME/Library/Application Support/p-reserve/p-reserve.sock"
  [ -S "$SOCKET" ] || refuse "no preserve serve of the launch agent answers here: $SOCKET is no socket (the package installs it; package-run.sh step 38)"
  exec 3< "$TTY" || refuse "cannot read $TTY"
fi

RECORD=$RECORDS/preserve-look-$(date -u +%Y%m%dT%H%M%SZ)-$$.log
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }

if [ "$MODE" = undo ]; then
  say "== undo"
  [ -f "$STATE" ] || { say "no earlier run left a state file"; say "the record: $RECORD"; exit 0; }
  old=$(sed -n 's/^R=//p' "$STATE")
  case "$old" in *..*) old='' ;; "${BASE%/}"/pl.??????) ;; *) old='' ;; esac
  [ -n "$old" ] || { say "the state file names a directory this script did not make: $STATE"; exit 1; }
  pids=$(pgrep -f "$old/" 2> /dev/null || true)
  [ -z "$pids" ] || { say "ending: $(echo $pids)"; kill $pids 2> /dev/null; sleep 1; }
  rm -rf "${old:?}"
  if [ -e "$old" ] || [ -n "$(pgrep -f "$old/" 2> /dev/null || true)" ]; then say "STILL THERE: $old or a process under it"; exit 1; fi
  rm -f "$STATE"
  say "removed $old and ended what ran under it"
  say "the record: $RECORD"
  exit 0
fi

W=$(mktemp -d "${BASE%/}/pl.XXXXXX") || refuse "cannot make a directory under $BASE"
printf 'R=%s\n' "$W" > "$STATE" || refuse "cannot write $STATE"
chmod 700 "$W" || refuse "cannot set the mode of $W"
APP_PID='' ENDING=0 RESULT=''

end_all() {
  [ -z "$APP_PID" ] || kill "$APP_PID" 2> /dev/null
  APP_PID=''
  pids=$(pgrep -f "$W/" 2> /dev/null | grep -vx "$$" || true)
  [ -z "$pids" ] || { kill $pids 2> /dev/null; sleep 1; }
  wait 2> /dev/null
}
# close_run CODE: nothing of the run is left but the record; the RESULT line and the record's path are the last two lines.
close_run() {
  ENDING=1
  end_all
  rm -rf "${W:?}" 2> /dev/null
  left=$(pgrep -f "$W/" 2> /dev/null | grep -vx "$$" || true)
  if [ -n "$left" ] || [ -e "$W" ]; then
    say "STILL THERE: $W or a process under it: sh crates/p-ledge/mac/hand-test/preserve-look-run.sh --undo"
    set -- 1
  else
    rm -f "$STATE"
  fi
  RESULT=${RESULT# }
  say "RESULT: ${RESULT:-no look was made}"
  say "the record, to send back:"
  say "$RECORD"
  trap - EXIT
  exit "$1"
}
stop() { say "STOP: $*"; close_run 1; }
trap '[ "$ENDING" = 1 ] || { trap "" HUP INT TERM; stop "interrupted"; }' HUP INT TERM
trap '[ "$ENDING" = 1 ] || stop "the script ended by itself, which is its fault"' EXIT

# -- the commit ------------------------------------------------------------------------------------------------------------
say "== the checkout"
COMMIT=$(git -C "$ROOT" rev-parse HEAD) || stop "git does not know the commit"
say "commit $COMMIT"
[ -z "$(git -C "$ROOT" status --porcelain --untracked-files=no)" ] || stop "tracked files of the checkout are changed: the run is for a commit"

# -- the build, once -------------------------------------------------------------------------------------------------------------
say ""
say "== the build (nobody is needed; several minutes the first time)"
command -v swift > /dev/null 2>&1 && say "$(swift --version 2> /dev/null | sed -n 1p)"
set -- --package-path "$APPS" --scratch-path "$W/build" -c release --product preserve-app
swift build "$@" < /dev/null > "$W/swift.out" 2>&1
rc=$?
tail -n 5 "$W/swift.out" >> "$RECORD"
if [ "$rc" != 0 ]; then
  say "The app did not compile. The compiler's errors, each with its file and line:"
  sed "s|$ROOT/||g" "$W/swift.out" | grep -E '(^|: )(fatal )?error:' | awk '!seen[$0]++' | head -n 40 | while IFS= read -r line; do say "  $line"; done
  stop "swift build of mac/apps failed; what the Mac needs: mac/apps/README.md"
fi
BIN=$(swift build "$@" --show-bin-path 2> /dev/null) || stop "swift does not say where it built"
sh "$APPS/bundle.sh" preserve "$BIN/preserve-app" "$W" || stop "the app's bundle was not made"
say "built: $W/preserve.app, unsigned, for the commit above"

# -- the looks -------------------------------------------------------------------------------------------------------------------
# look NAME WHAT [ARGUMENT...]: opens the app with the arguments, says what the window should show, asks one question,
# and takes the sample, the log lines and what the app printed where the answer is not y. Sets SEEN to y or n.
look() {
  name=$1 what=$2
  shift 2
  say ""
  say "== window: $name"
  say "+ $W/preserve.app/Contents/MacOS/preserve-app $* &"
  "$W/preserve.app/Contents/MacOS/preserve-app" "$@" < /dev/null > "$W/app-$name.out" 2>&1 3<&- &
  APP_PID=$!
  sleep 4
  if ! kill -0 "$APP_PID" 2> /dev/null; then
    say "the app ended at once: $(tail -n 3 "$W/app-$name.out" | tr '\n' ' ')"
    APP_PID=''
    SEEN=ended
    return
  fi
  say "NOW: a window titled preserve is open (if not: the drive symbol in the menu bar, Open window)."
  say "$what"
  say "Wait ten seconds and click each of the five panes."
  sleep 10
  perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true
  printf 'Is the side bar there with the five panes, and does each pane show its content: y or n (and, if you like, what you see instead), then return: '
  answer=''
  read -r answer <&3 || answer='(no answer)'
  printf 'answered: %s\n' "$answer" >> "$RECORD"
  case "$answer" in y) SEEN=y ;; *) SEEN=n ;; esac
  if [ "$SEEN" = n ]; then
    sample "$APP_PID" 3 -file "$RECORDS/preserve-look-$name-sample.txt" > /dev/null 2>&1 || true
    log show --last 2m --style compact --predicate "processID == $APP_PID" > "$RECORDS/preserve-look-$name-log.txt" 2>&1 || true
    say "a sample of the app and its log lines of this run: $RECORDS/preserve-look-$name-sample.txt and $RECORDS/preserve-look-$name-log.txt"
  fi
  cp "$W/app-$name.out" "$RECORDS/preserve-look-$name-out.txt" 2> /dev/null && say "what the app printed: $RECORDS/preserve-look-$name-out.txt"
  kill "$APP_PID" 2> /dev/null
  wait "$APP_PID" 2> /dev/null
  APP_PID=''
}

say ""
say "== the look, about a minute. Keep this terminal beside the window."
printf 'Press return when you are at the Mac: the app starts. '
read -r _ <&3 || stop "no answer at the terminal"
look fixed "It should show the side bar with Backup, Snapshots, Jobs, Repository and Setup, and on its right the Setup pane
(this Mac has no site: a pledge step, a line that nothing is backed up), or a notice, and not an empty window."
RESULT="$RESULT fixed=$SEEN"
if [ "$SEEN" != y ]; then
  # The other candidate: the notice alone. No preserve answers in this directory, so the connection says only that.
  mkdir "$W/none" || stop "cannot make $W/none"
  look notice-only "It should show the side bar with the five panes, a notice that preserve is not running, and on its
right the words Not connected. Nothing else comes from the connection." --socket-dir "$W/none"
  RESULT="$RESULT notice-only=$SEEN"
fi
say ""
say "== fixed=y: the side bar is drawn. fixed=n: notice-only=y says the notice is not the cause, notice-only=n that it is."
close_run 0
