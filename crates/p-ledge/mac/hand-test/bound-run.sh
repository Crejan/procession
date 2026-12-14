#!/bin/sh
# The check of pledge's bound key service on a Mac, as one run with one log. It asks a person nothing (the keychain may ask
# for codesign: Allow, never Always Allow). Nothing of it has run on a Mac before. The rows, of
# ../../../../doc/adr/preserves-bound-key-only-over-xpc.md:
#   bound_service_serves_only_preserve   a program of the team under another identifier and an ad-hoc one are not served
#   exec_after_connect_is_not_preserve   a request sent by another program, which then becomes the installed preserve by
#                                        exec before pledge reads it, is not served
#   pledge_serve_in_a_terminal           a pledge serve that launchd did not start says that it does not serve the
#                                        service, runs on, and does not take it from the launch agent's pledge
# What shows "served" is pledge's record: the test's tool (../../examples/bound-drive.rs) only ever asks to sign with a
# key nobody holds, which a pledge that serves it refuses and enters with the request's namespace. A control comes first
# (a copy signed as preserve, with the hardened runtime, is served and entered): without it nothing unanswered counts.
# The launch agent's pledge is the person's own: its record gains a few refused requests, namespace bound-run-*. It is
# stopped (SIGSTOP) for the seconds of the exec row and continued, also when the run ends early.
# WHAT IT DOES NOT SHOW: that preserve's backup logs in; the refusal of the bound key on agent.sock (setup-run.sh, which
# has the key); that the copy of the connection of the record's row can be kept: libxpc's public interface has none, so
# the sender is the one process, before and after its exec.
#
# It needs the signed package of a release of this commit installed, the Developer ID Application identity of the same team
# in the keychain, the Rust toolchain and a Terminal in your own login session. ci/hand-test/session.sh --rc 2 runs it.
# By itself, on the Mac, in Terminal, from the root of the checkout (it finds the identity and the team itself):
#   sh crates/p-ledge/mac/hand-test/bound-run.sh
#   sh crates/p-ledge/mac/hand-test/bound-run.sh --undo
# --team, --identity   the team and the identity's hash, where a caller has them already
# --target-dir         cargo's build directory; default WORK/target
# --log                default ~/procession-archives/hand-checks/bound-<time>.log
# --work               default ${TMPDIR:-/tmp}/pledge-bound-hand-test (the name must end so)
# --pledge, --preserve, --any-os   for the test of this script (tests/bound-run-test.sh) alone
# It removes its copies and its directories at every end, also a stopped or interrupted one; --undo does so for a run that
# was killed. The signed copies go first, also where the rest cannot be cleaned up
# (../../../../doc/adr/a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks.md).
# Exit code: 0 every check as expected, or the undo is done; 1 a check differed or something is left; 2 it could not start.
set -u
umask 077
LC_ALL=C
export LC_ALL

PRESERVE_ID=de.c-it-work.procession.preserve
OTHER_ID=de.c-it-work.procession.preserve.other
SERVICE=de.c-it-work.procession.pledge.bound
AGENT_LABEL=de.c-it-work.procession.pledge.serve

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
. "$HERE/found.sh" || exit 2

TEAM='' IDENTITY='' TARGET='' LOG='' UNDO=0 ANY_OS=0
PLEDGE=/usr/local/bin/pledge
PRESERVE=/usr/local/bin/preserve
WORK=${TMPDIR:-/tmp}
WORK=${WORK%/}/pledge-bound-hand-test
while [ $# -gt 0 ]; do
  case $1 in
    --team) [ $# -ge 2 ] || { echo "--team needs a value" >&2; exit 2; }; TEAM=$2; shift 2 ;;
    --identity) [ $# -ge 2 ] || { echo "--identity needs a value" >&2; exit 2; }; IDENTITY=$2; shift 2 ;;
    --target-dir) [ $# -ge 2 ] || { echo "--target-dir needs a value" >&2; exit 2; }; TARGET=$2; shift 2 ;;
    --log) [ $# -ge 2 ] || { echo "--log needs a value" >&2; exit 2; }; LOG=$2; shift 2 ;;
    --work) [ $# -ge 2 ] || { echo "--work needs a value" >&2; exit 2; }; WORK=${2%/}; shift 2 ;;
    --pledge) [ $# -ge 2 ] || { echo "--pledge needs a value" >&2; exit 2; }; PLEDGE=$2; shift 2 ;;
    --preserve) [ $# -ge 2 ] || { echo "--preserve needs a value" >&2; exit 2; }; PRESERVE=$2; shift 2 ;;
    --any-os) ANY_OS=1; shift ;;
    --undo) UNDO=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case $WORK in
  /*pledge-bound-hand-test) ;;
  *) echo "--work must be an absolute path ending in pledge-bound-hand-test: $WORK" >&2; exit 2 ;;
esac
AGENT=gui/$(id -u)/$AGENT_LABEL

# became_preserve PID: PID is the installed preserve as the exec row leaves it, `preserve catalog`, which stays only while
# it is suspended. The package's preserve serve runs the same program under another command.
became_preserve() {
  case $(ps -ww -o command= -p "$1" 2>/dev/null) in *"$PRESERVE catalog"*) return 0 ;; esac
  return 1
}

# clean_up: what a run left, by what it wrote down in WORK; fails where something stays.
clean_up() {
  [ -d "$WORK" ] || return 0
  if [ ! -f "$WORK/.made-by-bound-run" ]; then
    echo "$WORK exists and was not made by this script; left alone" >&2
    return 1
  fi
  # The signed copies go first: what cannot be cleaned up below leaves none of them behind.
  pkill -9 -f "$WORK/bin/" 2>/dev/null
  rm -rf "${WORK:?}/bin"
  if [ -f "$WORK/agent.stopped" ]; then
    # An agent that is no longer loaded (the package was removed) has nothing stopped.
    if ! launchctl kill SIGCONT "$AGENT" 2>/dev/null && launchctl print "$AGENT" >/dev/null 2>&1; then
      echo "pledge's launch agent is still stopped: launchctl kill SIGCONT $AGENT" >&2
      return 1
    fi
    rm -f "$WORK/agent.stopped"
  fi
  if [ -f "$WORK/exec.pid" ]; then
    p=$(cat "$WORK/exec.pid")
    if became_preserve "$p"; then kill -9 "$p" 2>/dev/null; fi
  fi
  if [ -f "$WORK/short.dir" ]; then
    d=$(cat "$WORK/short.dir")
    case $d in
      /tmp/pledge-bound.??????)
        case ${d#/tmp/pledge-bound.} in
          *[!A-Za-z0-9]*) ;;
          *)
            pkill -9 -f "serve --state-dir $(printf '%s' "$d" | sed 's/\./\\./g')/state " 2>/dev/null
            if [ -d "$d" ] && [ ! -h "$d" ] && [ -O "$d" ]; then rm -rf "${d:?}"; fi
            [ ! -e "$d" ] || { echo "$d is still there" >&2; return 1; } ;;
        esac ;;
    esac
  fi
  rm -rf "${WORK:?}"
  [ ! -e "$WORK" ]
}

if [ "$UNDO" = 1 ]; then
  clean_up || exit 1
  echo "undone: nothing of a run is left; the logs are kept"
  exit 0
fi

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || { echo "this test runs on a Mac only" >&2; exit 2; }; fi
[ ! -e "$WORK" ] || { echo "$WORK exists: a run was stopped; sh crates/p-ledge/mac/hand-test/bound-run.sh --undo" >&2; exit 2; }
for tool in git cargo codesign launchctl security pgrep pkill ps mktemp; do
  command -v "$tool" >/dev/null 2>&1 || { echo "$tool is not installed" >&2; exit 2; }
done
mkdir -p "$WORK/bin" || exit 2
: >"$WORK/.made-by-bound-run"
WORK=$(cd "$WORK" && pwd -P) || exit 2
# A second signal does not break the clean-up off.
trap 'trap "" HUP INT TERM; clean_up' EXIT
trap 'exit 1' HUP INT TERM
[ -n "$TARGET" ] || TARGET=$WORK/target
if [ -z "$IDENTITY" ] || [ -z "$TEAM" ]; then
  security find-identity -v -p codesigning >"$WORK/keychain" 2>&1
  developer_identities "$WORK/keychain" >"$WORK/developer"
  pick "$WORK/developer" "Developer ID Application identities" || { echo "no Developer ID Application identity was found or chosen" >&2; exit 2; }
  IDENTITY=${PICKED%% *}
  TEAM=$(team_of "${PICKED#* }")
fi
case $TEAM in
  [A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]) ;;
  *) echo "the team is not ten capital letters or digits" >&2; exit 2 ;;
esac
if [ -z "$LOG" ]; then
  mkdir -p "$HOME/procession-archives/hand-checks" || exit 2
  LOG=$HOME/procession-archives/hand-checks/bound-$(date -u +%Y%m%dT%H%M%SZ).log
fi
: >"$LOG" || exit 2

FAILED=0
say() { printf '%s\n' "$*" | tee -a "$LOG"; }
note() { printf '%s\n' "$*" >>"$LOG"; }
check() { # name, ok (0 or 1), what was seen
  if [ "$2" = 0 ]; then say "ok      $1"; else say "DIFFERS $1: $3"; FAILED=1; fi
}
stop() { say "STOP: $1; the log is $LOG"; exit 1; }

note "pledge's bound key service, hand test of a Mac"
note "date:        $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
note "uname:       $(uname -a)"
command -v sw_vers >/dev/null 2>&1 && note "sw_vers:     $(sw_vers 2>&1 | tr '\n' ' ')"
HEAD_COMMIT=$(git -C "$ROOT" rev-parse HEAD) || stop "no commit"
note "HEAD:        $HEAD_COMMIT"
DIRTY=$(git -C "$ROOT" status --porcelain -- crates Cargo.lock 2>&1)
[ -z "$DIRTY" ] || stop "crates or Cargo.lock of the checkout are changed: the run is for a commit"
for f in "$PLEDGE" "$PRESERVE"; do
  [ -x "$f" ] || stop "$f is not there: install the signed package of this commit's release first"
done
version=$("$PLEDGE" --version 2>&1)
note "version:     $version"
case $version in
  *"built from $(git -C "$ROOT" rev-parse --short=12 HEAD))"*) ;;
  *) stop "the installed pledge is not built from this commit: $version" ;;
esac
launchctl print "$AGENT" >/dev/null 2>&1 || stop "pledge's launch agent is not loaded in this session: $AGENT"

# The tool: built here, signed as copies. The copy under preserve's identifier has the hardened runtime, read back, or the
# run stops: without it any program could load its own code into that copy.
note "--- cargo build"
(cd "$ROOT" && CARGO_TARGET_DIR=$TARGET cargo build -p p-ledge --example bound-drive) >"$WORK/cargo.out" 2>&1
r=$?
cat "$WORK/cargo.out" >>"$LOG"
[ "$r" = 0 ] || stop "the tool is not built (cargo exit $r)"
sign_copy() { # name, identifier
  cp "$TARGET/debug/examples/bound-drive" "$WORK/bin/$1" || stop "cannot copy the tool"
  chmod 700 "$WORK/bin/$1"
  if ! codesign --force --options runtime --identifier "$2" --sign "$IDENTITY" "$WORK/bin/$1" </dev/null >"$WORK/sign.out" 2>&1; then
    cat "$WORK/sign.out" >>"$LOG"
    stop "$1 is not signed: codesign failed"
  fi
  codesign --display --verbose=4 "$WORK/bin/$1" </dev/null >"$WORK/flags.out" 2>&1
  cat "$WORK/flags.out" >>"$LOG"
  grep -q '^CodeDirectory .* flags=0x10000(runtime) ' "$WORK/flags.out" \
    || stop "$1 is not signed with the hardened runtime and nothing else"
}
sign_copy drive-preserve "$PRESERVE_ID"
sign_copy drive-other "$OTHER_ID"
cp "$TARGET/debug/examples/bound-drive" "$WORK/bin/drive-adhoc" || stop "cannot copy the tool"
chmod 700 "$WORK/bin/drive-adhoc"
codesign --force --sign - "$WORK/bin/drive-adhoc" </dev/null >>"$LOG" 2>&1 || stop "drive-adhoc is not signed ad hoc"

NS=bound-run-$(date -u +%Y%m%dT%H%M%SZ)-$$
# history: the record of the launch agent's pledge, into $WORK/history; a record that cannot be read shows nothing.
history() {
  "$PLEDGE" history >"$WORK/history" 2>"$WORK/history.err" || { cat "$WORK/history.err" >>"$LOG"; stop "pledge history failed"; }
}
# entered NAMESPACE: the record has a request with that namespace.
entered() { history; grep -E "namespace=$1( |\$)" "$WORK/history" >"$WORK/entry"; }
# served COPY NAMESPACE: COPY is answered and the record has its request, as preserve's.
served() {
  out=$("$WORK/bin/$1" "$TEAM" ask "$2" 2>&1); r=$?
  note "$1 $2: exit $r: $out"
  [ "$r" = 0 ] && entered "$2" && grep -q "program=signed:$TEAM:$PRESERVE_ID " "$WORK/entry"
}

if served drive-preserve "$NS-control"; then
  say "ok      the control: a copy signed as preserve, with the hardened runtime, is served and entered in the record"
  note "$(cat "$WORK/entry")"
else
  say "DIFFERS the control: a copy signed as preserve is not served, or not entered: exit $r, said: $out"
  stop "without the control, a request that is not answered shows nothing"
fi

for c in drive-other drive-adhoc; do
  out=$("$WORK/bin/$c" "$TEAM" ask "$NS-$c" 2>&1); r=$?
  note "$c: exit $r: $out"
  check "bound_service_serves_only_preserve: $c is not answered" "$([ "$r" = 3 ] && echo 0 || echo 1)" "exit $r, said: $out"
  if entered "$NS-$c"; then e=1; else e=0; fi
  check "bound_service_serves_only_preserve: the record has no request of $c" "$e" "$(cat "$WORK/entry")"
done

# exec_after_connect_is_not_preserve: the launch agent is stopped, so that pledge reads what drive-other sent only when the
# process under that id is already the installed preserve, which stays there, suspended. A request of the control sent
# after it, in the same stop, shows that what waited is read.
: >"$WORK/agent.stopped"
launchctl kill SIGSTOP "$AGENT" >>"$LOG" 2>&1 || stop "cannot stop $AGENT"
"$WORK/bin/drive-other" "$TEAM" send-then-exec "$NS-exec" "$PRESERVE" >"$WORK/exec.out" 2>&1 &
EXEC=$!
echo "$EXEC" >"$WORK/exec.pid"
n=0
until became_preserve "$EXEC" || [ "$n" -ge "$HANG_GUARD" ]; do sleep 1; n=$((n + 1)); done
if became_preserve "$EXEC"; then became=0; else became=1; fi
"$WORK/bin/drive-preserve" "$TEAM" ask "$NS-queued" >"$WORK/queued.out" 2>&1 &
QUEUED=$!
sleep 2
launchctl kill SIGCONT "$AGENT" >>"$LOG" 2>&1 || stop "cannot continue $AGENT"
rm -f "$WORK/agent.stopped"
wait "$QUEUED"
r=$?
note "send-then-exec: $(cat "$WORK/exec.out")"
note "queued control: exit $r: $(cat "$WORK/queued.out")"
check "exec_after_connect_is_not_preserve: the sender sent and became the installed preserve" \
  "$([ "$became" = 0 ] && grep -q '^sent; ' "$WORK/exec.out" && echo 0 || echo 1)" "$(cat "$WORK/exec.out")"
check "exec_after_connect_is_not_preserve: the control sent behind it is served, so what waited was read" \
  "$([ "$r" = 0 ] && entered "$NS-queued" && echo 0 || echo 1)" "exit $r, said: $(cat "$WORK/queued.out")"
sleep 3
check "exec_after_connect_is_not_preserve: the process was still the installed preserve then" \
  "$(became_preserve "$EXEC" && echo 0 || echo 1)" "process $EXEC is gone or another"
if entered "$NS-exec"; then e=1; else e=0; fi
check "exec_after_connect_is_not_preserve: its request is not served" "$e" "$(cat "$WORK/entry")"
if became_preserve "$EXEC"; then kill -9 "$EXEC" 2>/dev/null; wait "$EXEC" 2>/dev/null; fi
rm -f "$WORK/exec.pid"

# pledge_serve_in_a_terminal: a release's pledge serve that launchd did not start, with directories of its own. A Unix
# socket's path is at most 103 bytes on a Mac and WORK is too long for one.
SHORT=$(mktemp -d /tmp/pledge-bound.XXXXXX) || stop "cannot make the directory of the second pledge serve"
printf '%s\n' "$SHORT" >"$WORK/short.dir"
"$PLEDGE" serve --state-dir "$SHORT/state" --socket-dir "$SHORT/run" </dev/null >"$WORK/serve.out" 2>&1 &
SERVE=$!
words="the XPC service $SERVICE is not served by this pledge"
n=0
until grep -qF "$words" "$WORK/serve.out" || [ "$n" -ge "$HANG_GUARD" ]; do sleep 1; n=$((n + 1)); done
sleep 3
cat "$WORK/serve.out" >>"$LOG"
check "pledge_serve_in_a_terminal: it says that it does not serve $SERVICE" \
  "$(grep -qF "$words" "$WORK/serve.out" && echo 0 || echo 1)" "it said: $(tail -n 3 "$WORK/serve.out" | tr '\n' ' ')"
out=$("$PLEDGE" status --state-dir "$SHORT/state" --socket-dir "$SHORT/run" 2>&1); r=$?
note "status of the second pledge: exit $r: $out"
check "pledge_serve_in_a_terminal: it runs on and answers pledge status" \
  "$(kill -0 "$SERVE" 2>/dev/null && [ "$r" = 0 ] && echo 0 || echo 1)" "exit $r, said: $out"
check "pledge_serve_in_a_terminal: the service stays the launch agent's" \
  "$(served drive-preserve "$NS-after" && echo 0 || echo 1)" "a request is not served, or not in the launch agent's record"
# Its directories are the run's own and go next: nothing of it is to be saved.
kill -9 "$SERVE" 2>/dev/null
wait "$SERVE" 2>/dev/null

note "the record of your pledge has the refused requests of this run, namespace $NS-*"
trap '' HUP INT TERM
trap - EXIT
if clean_up; then say "ok      nothing of the run is left"; else say "DIFFERS something of the run is left: sh crates/p-ledge/mac/hand-test/bound-run.sh --undo"; FAILED=1; fi

if [ "$FAILED" = 0 ]; then
  say "all checks as expected, for commit $HEAD_COMMIT; the log is $LOG"
  exit 0
fi
say "a check differed; the log is $LOG"
exit 1
