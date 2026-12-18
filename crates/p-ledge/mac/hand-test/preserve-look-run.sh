#!/bin/sh
# The look at preserve's window from a checkout, on the operator's Mac, with a dump of the window's view tree. It builds
# preserve's app from the checkout once, as the LOOK build (the compiler gets -DPRESERVE_LOOK; mac/apps/Sources/PreserveApp/
# Look.swift is compiled only then, and package.sh gives no such flag, so the release build holds none of it), and opens it
# twice against the preserve serve of the launch agent that runs on this Mac, and asks one question per window:
#   fixed        the app as it starts. Two windows open: "preserve", and "preserve frozen copy", which is the same side bar
#                (PaneWindow with the same six panes) drawn from a copy of the first connected state that nothing writes into.
#   notice-only  the app against a directory in which no preserve answers: the notice and no other change from the connection.
# Each question is whether the window shows the side bar with Backup, Snapshots, Jobs, Repository and Setup. The app writes,
# in the look build only, three dumps of every window (the window is up; right after the first state; two seconds later), each
# a text file with a PNG per window, into a directory of this run. What the three answers say:
#   preserve n, frozen copy y   the window is emptied by something the model or the session does after the first state
#                               (a write), or by the SwiftUI scene that hosts it; the three dumps say which (no rows, rows
#                               that are not shown, or another side bar).
#   preserve n, frozen copy n   a copy that nothing writes into is empty too: the cause is what the window hands PaneWindow
#                               for a connected state, or PaneWindow's own handling of it, not a write.
#   preserve y                  the blank window did not appear this time: the dumps are the baseline of a window that
#                               draws, and the run is no finding (run it again; the blank window came with the connection).
# After each window run the script reads the last text dump itself (judge, below) and says per window whether the split view is
# as high as the content of its window, "ok", or "higher" or "lower" with the view sizes in the record; the RESULT line carries
# that as layout-fixed=preserve=ok,preserve-frozen-copy=ok and layout-notice-only=preserve=ok, beside the person's answers. The
# answers are the record of what was seen, the layout words are what the dump says; for a window that is laid out as high as
# its window the dump says ok, and the answer is y for every window.
# The notice-only dump is the same tree for a window that draws, to be set beside the others. A frozen copy that is empty
# while "preserve" draws would only show that its AppKit host differs from the scene's: it opens from AppKit.
# The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), from the root of the checkout:
#   sh crates/p-ledge/mac/hand-test/preserve-look-run.sh
#   sh crates/p-ledge/mac/hand-test/preserve-look-run.sh --undo
# It needs swift with SwiftPM and a macOS SDK that has SwiftUI, and iconutil for the app's icon (mac/apps/README.md); no identity, no network, no value.
# Its app is the bundle that mac/apps/bundle.sh makes, unsigned, started by its program as app-run.sh starts pledge's.
# preserve serve lets in every program of the user (p_ermit::peer, Policy::OwnUser), so the unsigned app is connected as the
# installed one is. pledge lets in only the signed app, so the Setup pane says in its first step that pledge did not answer
# this app: that is expected here and has nothing to do with the window.
# It leaves alone: /Applications/preserve.app, the launch agents, the keychain, every state of pledge and preserve (the app
# only reads). It writes: a directory of its own under /tmp, which it removes with the build in it, and its record, the
# dump of the windows (text and PNG, an app with no site: no secret), a sample and a log where a window was empty, under
# ~/procession-archives/hand-checks, and a tar of that directory beside it. The last lines say which two files to send back.
# The installed preserve.app must not run (the drive symbol in the menu bar, Quit): two windows of that name would be one too
# many to tell apart.
# The build takes several minutes the first time (not measured; the release build of the two apps takes about that);
# the looks about two minutes. About 5 minutes of a person after the build. Every question takes y, yes, n or no in any
# case, with words after it kept in the record; anything else is asked again.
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
    -h|--help) sed -n '2,/^# not start\./p' "$0"; exit 0 ;;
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
  for tool in git swift iconutil pgrep awk grep sed tr sleep date mktemp cp perl sample log tar; do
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
# What the app and the script write besides the record: one directory per window run, and a tar of it for the person to send.
FILES=${RECORD%.log}-files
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
  [ ! -d "$FILES" ] || tar -cf "$FILES.tar" -C "$RECORDS" "$(basename "$FILES")" 2> /dev/null || say "the tar of $FILES was not made"
  left=$(pgrep -f "$W/" 2> /dev/null | grep -vx "$$" || true)
  if [ -n "$left" ] || [ -e "$W" ]; then
    say "STILL THERE: $W or a process under it: sh crates/p-ledge/mac/hand-test/preserve-look-run.sh --undo"
    set -- 1
  else
    rm -f "$STATE"
  fi
  RESULT=${RESULT# }
  say "RESULT: ${RESULT:-no look was made}"
  if [ -f "$FILES.tar" ]; then
    say "send back these two files: the dump of the windows (text files and PNGs of an app with no site: no secret), and the record:"
    say "$FILES.tar"
  else
    say "send back the record:"
  fi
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
# The look build: the one place that gives the compiler the flag of the dump. The release build (package.sh) gives none.
set -- --package-path "$APPS" --scratch-path "$W/build" -c release --product preserve-app -Xswiftc -DPRESERVE_LOOK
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
say "built: $W/preserve.app, unsigned, the look build (with the dump), for the commit above"

# -- the looks -------------------------------------------------------------------------------------------------------------------
# ask NAME QUESTION: asks until the first word of the answer is y, yes, n or no, in any case (a note after it is kept). Sets YN to
# y or n and writes the whole answer into the record. Where there is no more input, there is no person: the run stops.
ask() {
  qname=$1 qtext=$2
  while :; do
    perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true
    printf '%s\n  Answer y, yes, n or no (a few words after it are kept in the record), then return: ' "$qtext"
    answer=''
    read -r answer <&3 || { echo; stop "no answer at the terminal"; }
    printf 'answered (%s): %s\n' "$qname" "$answer" >> "$RECORD"
    first=$(printf '%s' "$answer" | sed 's/^[[:space:]]*//; s/[^A-Za-z].*$//' | tr 'A-Z' 'a-z')
    case "$first" in
      y|yes) YN=y; return ;;
      n|no) YN=n; return ;;
    esac
    printf 'That is not yes or no: "%s".\n' "$answer"
  done
}

# judge NAME: reads the last text dump of the window run NAME (the highest of 1-, 2- and 3-: the latest moment) and says,
# per window of the app, whether the split view is as high as the content view of its window. A window whose split view is
# higher is laid out larger than it is, and what shows of it is a part: the blank window of 2026-12-17 was 2032 points in 500.
# Sets LAYOUT for the RESULT line: window=ok, window=higher or window=lower, a window per word, ',' between; no-dump where
# no dump was written, no-window where the dump holds no window with a split view. The record names the view sizes. It is
# the script's own reading of the dump: the person's answer stays the record of what was seen.
judge() {
  jfile=$(ls "$FILES/$1"/[123]-*.txt 2> /dev/null | sort | tail -n 1)
  LAYOUT=no-dump
  if [ -z "$jfile" ]; then say "layout ($1): no dump was written"; return; fi
  rows=$(awk '
    function rect(line,    r) {
      if (!match(line, /frame=[{][{][-0-9.]+, [-0-9.]+[}], [{][0-9.]+, [0-9.]+[}][}]/)) return ""
      r = substr(line, RSTART + 6, RLENGTH - 6)
      return r
    }
    function wh(r,    s) { s = r; sub(/^[{][{][-0-9.]+, [-0-9.]+[}], [{]/, "", s); sub(/[}][}]$/, "", s); sub(/, /, "x", s); return s }
    function height(r,    s) { s = wh(r); sub(/^[0-9.]+x/, "", s); return s + 0 }
    function flush(    slug, verdict, d) {
      if (title == "" || split_rect == "") return
      slug = title; gsub(/[^A-Za-z0-9]/, "-", slug)
      d = height(split_rect) - height(content_rect)
      verdict = (d > 1) ? "higher" : (d < -1) ? "lower" : "ok"
      print slug "|" verdict "|" wh(content_rect) "|" wh(split_rect) "|" host_rect
    }
    /^window class=/ {
      flush(); title = ""; content_rect = ""; split_rect = ""; host_rect = ""
      if (match($0, /title="[^"]*"/)) title = substr($0, RSTART + 7, RLENGTH - 8)
      next
    }
    title == "" { next }
    /^  [^ ].* at 0x.* frame=/ && content_rect == "" { content_rect = rect($0); next }
    /NavigationSplitRepresentable/ && host_rect == "" { host_rect = rect($0); next }
    / NSSplitView at / && split_rect == "" { split_rect = rect($0); next }
    END { flush() }
  ' "$jfile")
  if [ -z "$rows" ]; then LAYOUT=no-window; say "layout ($1): the dump holds no window with a split view"; return; fi
  LAYOUT=''
  while IFS='|' read -r slug verdict content splitv host; do
    LAYOUT="${LAYOUT:+$LAYOUT,}$slug=$verdict"
    if [ "$verdict" = ok ]; then
      say "layout ($1): window $slug: the split view is $splitv, as high as the content of the window ($content)"
    else
      say "layout ($1): window $slug is $verdict than the window: content of the window $content, split view $splitv, its platform host $host"
    fi
  done <<ROWS
$rows
ROWS
}

# look NAME FROZEN WHAT [ARGUMENT...]: opens the app with the arguments and the directory of its dump, says what the window should
# show, and asks one question per window: about "preserve", and, where FROZEN is 1, about "preserve frozen copy". Sets SEEN (and
# FROZEN_SEEN) to y or n, or SEEN to ended. Takes a sample and the log lines of the app where "preserve" is not drawn.
look() {
  name=$1 frozen=$2 what=$3
  shift 3
  LAYOUT=no-dump
  mkdir -p "$FILES/$name" || stop "cannot make $FILES/$name"
  say ""
  say "== window: $name"
  say "+ PRESERVE_LOOK_DIR=$FILES/$name $W/preserve.app/Contents/MacOS/preserve-app $* &"
  PRESERVE_LOOK_DIR="$FILES/$name" "$W/preserve.app/Contents/MacOS/preserve-app" "$@" < /dev/null > "$W/app-$name.out" 2>&1 3<&- &
  APP_PID=$!
  sleep 4
  if ! kill -0 "$APP_PID" 2> /dev/null; then
    say "the app ended at once: $(tail -n 3 "$W/app-$name.out" | tr '\n' ' ')"
    APP_PID=''
    SEEN=ended FROZEN_SEEN=ended
    return
  fi
  say "NOW: a window titled preserve is open (if not: the drive symbol in the menu bar, Open window)."
  [ "$frozen" != 1 ] || say "A second window titled preserve frozen copy opens by itself a moment after the first (it may lie over it: move it)."
  say "$what"
  say "Wait ten seconds, and click each of the six panes of the window preserve."
  sleep 10
  ask "$name preserve" "Does the window preserve show the side bar with its six panes, Backup, What is backed up, Snapshots, Jobs, Repository and Setup?"
  SEEN=$YN FROZEN_SEEN=''
  if [ "$frozen" = 1 ]; then
    ask "$name preserve frozen copy" "Does the window preserve frozen copy show the side bar with its six panes? (Clicks there change nothing in it.)"
    FROZEN_SEEN=$YN
  fi
  if [ "$SEEN" = n ]; then
    sample "$APP_PID" 3 -file "$FILES/$name/sample.txt" > /dev/null 2>&1 || true
    log show --last 2m --style compact --predicate "processID == $APP_PID" > "$FILES/$name/log.txt" 2>&1 || true
    say "a sample of the app and its log lines of this run: $FILES/$name/sample.txt and log.txt"
  fi
  cp "$W/app-$name.out" "$FILES/$name/app-out.txt" 2> /dev/null && say "what the app printed: $FILES/$name/app-out.txt"
  kill "$APP_PID" 2> /dev/null
  wait "$APP_PID" 2> /dev/null
  APP_PID=''
  dumps=$(ls "$FILES/$name"/[123]-*.txt 2> /dev/null | wc -l | tr -d ' ')
  pngs=$(ls "$FILES/$name"/*.png 2> /dev/null | wc -l | tr -d ' ')
  say "the app's dump of this window run: $dumps text files and $pngs PNGs in $FILES/$name (the look build writes 3 text files, or 2 where no state arrives)"
  judge "$name"
}

say ""
say "== the look, about two minutes. Keep this terminal beside the windows."
printf 'Press return when you are at the Mac: the app starts. '
read -r _ <&3 || stop "no answer at the terminal"
look fixed 1 "It should show the side bar with Backup, Snapshots, Jobs, Repository and Setup, and on its right the Setup pane
(this Mac has no site: a pledge step, a line that nothing is backed up), or a notice, and not an empty window."
RESULT="$RESULT fixed=$SEEN"
[ "$SEEN" = ended ] || RESULT="$RESULT frozen=$FROZEN_SEEN"
RESULT="$RESULT layout-fixed=$LAYOUT"
# The other candidate, answered before for a window that draws, and kept as the dump of one that does: the notice alone.
mkdir "$W/none" || stop "cannot make $W/none"
look notice-only 0 "It should show the side bar with the six panes, a notice that preserve is not running, and on its
right the words Not connected. Nothing else comes from the connection." --socket-dir "$W/none"
RESULT="$RESULT notice-only=$SEEN layout-notice-only=$LAYOUT"
say ""
say "== fixed=n frozen=y: a write empties the window; fixed=n frozen=n: what is handed over or PaneWindow itself; fixed=y: no blank window this time."
close_run 0
