#!/bin/sh
# The operator's hand check of the rule per command and peer of pledge's control.sock, on a Mac, as one run: a pledge signed as a
# release's reads its own team from its own signature, admits on control.sock only programs of that team by their code
# signature, gives preserve's app exactly status, keys.list and backup.target, and preserve's engine (its daemon and
# command line) no command: it asks for its target over pledge's Mach service. The rule
# is tested in the Linux guest against a model of what a Mac says of a process; this shows that a Mac says it. One record of it.
# The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), in the checkout that is on the commit to
# check, with a Developer ID Application identity in the login keychain, from the root of the checkout:
#   sh crates/p-ledge/mac/hand-test/control-run.sh
#   sh crates/p-ledge/mac/hand-test/control-run.sh --undo
# It takes no value: the commit is the checkout's own (shown in step 1; the run stops where tracked files differ), and the
# identity is the one Developer ID Application identity of the keychain (with several, one question asks for its number).
# --commit and --identity name them for a test.
#
# In parts, so that every signature falls into the time a person is there and the rest runs unattended:
#   sh crates/p-ledge/mac/hand-test/control-run.sh --phase build    steps 1 and 2; asks nothing
#   sh crates/p-ledge/mac/hand-test/control-run.sh --phase sign     steps 1 and 3: every signature, so every prompt of the keychain
#   sh crates/p-ledge/mac/hand-test/control-run.sh --phase check    steps 1 and from 4 on; signs nothing, asks nothing
# build and sign keep the run's directory for the next part, each with its own record. A part that stops, and check at its
# end, takes it away.
# Exit code: 0 every step as expected or to see, or the undo is done; 1 a step differed, the run stopped or something is left;
# 2 it could not start.
#
# `codesign` may ask for the keychain's password before it uses the identity's key (eight signatures here): answer Allow, never
# Always Allow. Whether it asked or not, the run goes on; a signature that took longer than 3 seconds is listed as probably
# having waited for it. The team of the identity is read from the signatures made and appears in the record only.
# It makes no key (every request that would make one is refused or has bad arguments), writes nothing outside
# its own directory under /tmp, installs nothing and uses the state and socket directories of its own, never yours. The signed
# copies carry the identifiers of the release's programs; they are copies in that directory and are taken away with it.
#
# The steps, each with what it runs. The programs are pledge and the example `control-peer` of p-ledge, built into a directory of
# this run and copied once for each signature (the identifier is the one given to codesign; ID is de.c-it-work.procession):
#   1 the checkout is on COMMIT, tracked files unchanged:   git rev-parse HEAD; git diff --quiet HEAD
#   2 the build:  cargo build -p p-ledge --bin pledge --example control-peer --target-dir $R/target
#   3 the signatures, hardened runtime and the identity unless said:
#       pledge    ID.pledge          the serving pledge
#       cli       ID.pledge          pledge's command line
#       app       ID.pledge.app      pledge's app
#       pres      ID.preserve.app    preserve's app
#       engine    ID.preserve        preserve's engine: a client with no command here
#       other     ID.control-check.other   a program of the team that is none of them
#       plain     ID.preserve.app, without the hardened runtime
#       adhoc     ID.preserve.app, ad-hoc (codesign --sign -)
#   4 pledge serve, as a release's, with a state directory and a socket directory of this run, keys in files:
#       it says on its standard error that only programs signed by team TEAM may use control.sock (it read its own team)
#   5 who is let in, with the example as each program, control-peer send SOCKET status:
#       cli app     the reply, ok, with protocol.commands of every command (record among them)
#       pres        the reply, ok, with protocol.commands exactly ["status","keys.list","backup.target"], events
#                   false, and no person, broker or keys in it
#       engine      error refused: let in, and status is none of its commands
#       other plain adhoc   `dropped`, and pledge says on its standard error that a connection was dropped, with why
#       pres via /usr/bin/nc  `dropped`: the connecting process is Apple's nc, though preserve's app started it
#   6 what preserve's app may say, as pres:
#       keys.list           ok, keys []
#       record, programs.list, programs.admit, events.subscribe, jobs.list   error refused
#       keys.create shared, and bound for another program, for a path or for signed:TEAM:ID.preserve   error refused:
#                           the app makes no key, preserve's is made at pledge's setup
#       backup.target       error no-backup: let in, and this pledge was set up from no bundle
#     and as engine: backup.target, keys.list, record, and keys.create bound for itself   error refused
#   7 what pledge's own programs may say, as cli: record ok with entries, jobs.list ok, events.subscribe ok with seq,
#     keys.create bound for /usr/bin/ssh error bad-arguments (a name that a signature gives, not a path), keys.list keys [],
#     backup.target error no-backup
#   8 pledge is ended, and nothing of the run is left
# WHAT THIS DOES NOT SHOW: the person's yes (the question on a terminal, the key holder's check): a key is never made here;
# preserve's app, its daemon and pledge's app themselves (not signed here); a backup target that is answered (no setup is run
# here: what a setup keeps and backup.target answers is tested in the Linux guest and is no code of a Mac's own); a signature
# of another kind than these. The identity is read when the connection is accepted. Valid for the commit it names.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
. "$HERE/found.sh" || exit 2
ID=de.c-it-work.procession
BASE=${CONTROL_RUN_BASE:-/tmp}

usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/control-run.sh [--phase build|sign|check]
      builds pledge and the example control-peer, signs eight copies, serves control.sock with a pledge signed as a release's
      and looks at who is let in and what each may say. It makes no key, installs nothing and keeps nothing but its record
  sh crates/p-ledge/mac/hand-test/control-run.sh --undo
      ends what an earlier run left that this script made, removes its directory, and says what is still there
  --phase PART      one part of the run: build, then sign (every signature), then check; without it, all three
  --commit COMMIT   for a test: the commit this checkout must be on; without it, the checkout's own
  --identity HASH   for a test: the identity to sign with, 40 hex digits; without it, found in the keychain
  --target-dir DIR  cargo's build directory, the same for every part, for a script that calls this one; one of this
                    run's own without it
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run COMMIT='' IDENTITY='' ANY_OS=0 PHASE=all TARGET=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
    --identity) [ "$#" -ge 2 ] || refuse "--identity needs the 40 hex digits"; IDENTITY=$2; shift 2 ;;
    --phase) [ "$#" -ge 2 ] || refuse "--phase needs build, sign or check"; PHASE=$2; shift 2 ;;
    --target-dir) [ "$#" -ge 2 ] || refuse "--target-dir needs a directory"; TARGET=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done
case "$PHASE" in all|build|sign|check) ;; *) refuse "--phase is build, sign or check" ;; esac

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
[ -n "${HOME:-}" ] || refuse "HOME is not set"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/control.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

# ours DIR: whether DIR is a directory this script makes.
ours() {
  real=$(cd "$BASE" 2> /dev/null && pwd -P)
  case "$1" in */../*|*/..) return 1 ;; esac
  case "$1" in "$BASE"/control-run.*|"${real%/}"/control-run.*|/tmp/control-run.*|/private/tmp/control-run.*) return 0 ;; esac
  return 1
}
# kept NAME: what the state file of an earlier part says of NAME.
kept() { sed -n "s/^$1=//p" "$STATE"; }
# in_phase PART: whether this run does that part.
in_phase() { [ "$PHASE" = all ] || [ "$PHASE" = "$1" ]; }

R='' MADE='' TEAM='' DONE='' KEEP=0 NEXT=''
if [ "$MODE" = run ]; then
  for tool in git cargo codesign security pgrep awk grep sed sleep date mktemp cp cksum; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
  HEAD_NOW=$(git -C "$ROOT" rev-parse HEAD 2> /dev/null) || refuse "$ROOT is no git checkout"
  case "$PHASE" in
    all|build)
      [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/control-run.sh --undo"
      MADE=$HEAD_NOW ;;
    sign|check)
      before=build; [ "$PHASE" = sign ] || before=sign
      [ -f "$STATE" ] || refuse "nothing is kept of an earlier part: sh crates/p-ledge/mac/hand-test/control-run.sh --phase build first"
      [ "$(kept DONE)" = "$before" ] || refuse "--phase $PHASE follows --phase $before, which has not ended well here; sh crates/p-ledge/mac/hand-test/control-run.sh --undo, then --phase build"
      R=$(kept R) MADE=$(kept COMMIT) TEAM=$(kept TEAM)
      { ours "$R" && [ -d "$R" ]; } || refuse "the directory of the earlier part is not there: sh crates/p-ledge/mac/hand-test/control-run.sh --undo"
      # Refused, not stopped: what was built and signed stays until the checkout is that commit again.
      [ "$HEAD_NOW" = "$MADE" ] || refuse "what is kept was made of $MADE and this checkout is on $HEAD_NOW: check that commit out, or sh crates/p-ledge/mac/hand-test/control-run.sh --undo"
      git -C "$ROOT" diff --quiet HEAD || refuse "tracked files of the checkout are changed" ;;
  esac
  [ -n "$COMMIT" ] || COMMIT=$MADE
  if in_phase sign; then
    if [ -z "$IDENTITY" ]; then
      found=$(mktemp -d "${TMPDIR:-/tmp}/hand-found.XXXXXX") || refuse "cannot make a temporary directory"
      security find-identity -v -p codesigning > "$found/keychain" 2>&1
      developer_identities "$found/keychain" > "$found/developer"
      pick "$found/developer" "Developer ID Application identities"
      rm -rf "$found"
      [ -n "$PICKED" ] || refuse "no Developer ID Application identity was found or chosen: security find-identity -v -p codesigning"
      IDENTITY=${PICKED%% *}
    fi
    printf '%s\n' "$IDENTITY" | grep -qx '[0-9A-Fa-f]\{40\}' || refuse "--identity is 40 hex digits: security find-identity -v -p codesigning"
  fi
fi

RECORD=$RECORDS/control-$(date -u +%Y%m%dT%H%M%SZ)-$$.log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
# Short, for a socket's path has at most 103 bytes on a Mac and pledge's longest is 33 beyond the directory.
if [ -z "$R" ]; then
  WORK=$(mktemp -d "$BASE/control-run.XXXXXX") || refuse "cannot make a temporary directory under $BASE"
  R=$(cd "$WORK" && pwd -P) || refuse "cannot read the temporary directory's path"
fi
WORK=$R
: > "$WORK/verdicts"

STARTED=0 STEP='' DIFF=0 DIFFS=0 RC=0 SERVER=''
SOCK=$R/run/control.sock

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  end_server
  kill_children
  if [ "$KEEP" = 1 ]; then
    save
    say "kept for the next part: $R"
    say "next: sh crates/p-ledge/mac/hand-test/control-run.sh --phase $NEXT"
  else
    rm -rf "$WORK"
    if [ -z "$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)" ]; then rm -f "$STATE"; else say "STILL THERE: a process under $R; sh crates/p-ledge/mac/hand-test/control-run.sh --undo"; fi
  fi
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

end_server() {
  [ -z "$SERVER" ] || { kill "$SERVER" 2> /dev/null; wait "$SERVER" 2> /dev/null; SERVER=''; }
}

# kill_children: a process whose command starts under this run's directory.
kill_children() {
  pids=$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)
  [ -z "$pids" ] || { say "ending left processes: $(echo $pids)"; kill $pids 2> /dev/null; sleep 1; }
}

save() { printf 'R=%s\nDONE=%s\nCOMMIT=%s\nTEAM=%s\n' "$R" "$DONE" "$MADE" "$TEAM" > "$STATE"; }

# undo: ends a process of an earlier run and removes its directory, and says what is still there.
undo() {
  [ -f "$STATE" ] || { say "no earlier run left a state file"; return 0; }
  old=$(sed -n 's/^R=//p' "$STATE")
  ours "$old" || { say "the state file names a directory this script did not make: $old"; return 1; }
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
  STOPPED=1
  summary
  leave 1
}

said() { grep -v '^$' "$WORK/out" | tail -n 3 | awk 'NR > 1 { printf " / " } { printf "%s", $0 } END { print "" }'; }
has() { grep -qF -- "$1" "$WORK/out"; }
expect() { has "$1" || differ "expected \"$1\"; it said: $(said)"; }
refute() { has "$1" && differ "did not expect \"$1\"; it said: $(said)"; }
must() { [ "$RC" = 0 ] || stop "step $STEP failed (exit $RC): $(said)"; }

summary() {
  say ""
  say "== summary, step by step"
  while IFS= read -r line; do say "$line"; done < "$WORK/verdicts"
  if [ "${STOPPED:-0}" = 1 ]; then say "the run stopped: the steps after it did not run"
  elif [ "$DIFFS" = 0 ]; then say "every step as expected or to see"
  else say "$DIFFS steps differed"
  fi
}

trap 'say "interrupted"; leave 1' INT TERM
trap '[ -z "$STEP" ] || { say "ended in step $STEP"; leave 1; }' EXIT

# sign LINE: a signature; says when it took long, which is the keychain asking.
sign() {
  t0=$(date +%s)
  run "$1"
  t1=$(date +%s)
  [ "$((t1 - t0))" -le 3 ] || see "that signature took $((t1 - t0)) s: probably it waited for the keychain"
  must
}

# ask VARIANT NAME [ARGS]: the example, as the program signed so, sends NAME on control.sock.
# ARGS is a JSON object with no single quote in it.
ask() { v=$1; n=$2; a=${3:-'{}'}; run "$R/bin/$v send $SOCK $n '$a'"; must; }
dropped() { expect "dropped"; }
ok() { expect '"result":"ok"'; }
refused() { expect '"error":"refused"'; }

# -- 1 the checkout ----------------------------------------------------------------------------------------------------
[ -n "$TARGET" ] || TARGET=$R/target
PLEDGE=$TARGET/debug/pledge
PEER=$TARGET/debug/examples/control-peer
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

if in_phase build; then
# -- 2 the build -------------------------------------------------------------------------------------------------------------
begin 2 "the build"
run "cd $ROOT && cargo build -p p-ledge --bin pledge --example control-peer --target-dir $TARGET"; must
mkdir -p "$R/bin" "$R/state" "$R/run" || stop "cannot make the directories of the run"
chmod 700 "$R/state" "$R/run"
[ -x "$PLEDGE" ] || stop "the build made no $PLEDGE"
[ -x "$PEER" ] || stop "the build made no $PEER"
finish
fi

if in_phase sign; then
# -- 3 the signatures -----------------------------------------------------------------------------------------------------
begin 3 "the signatures"
run "security find-identity -v -p codesigning"
has "$IDENTITY" || differ "the identity $IDENTITY is not among the valid ones"
has "Developer ID Application" || differ "no Developer ID Application identity is listed"
cp "$PLEDGE" "$R/bin/pledge" || stop "cannot copy pledge"
for v in cli app pres engine other plain adhoc; do cp "$PEER" "$R/bin/$v" || stop "cannot copy the example"; done
dev() { echo "codesign --force --options runtime --timestamp=none --identifier $1 --sign $IDENTITY $2"; }
sign "$(dev $ID.pledge "$R/bin/pledge")"
sign "$(dev $ID.pledge "$R/bin/cli")"
sign "$(dev $ID.pledge.app "$R/bin/app")"
sign "$(dev $ID.preserve.app "$R/bin/pres")"
sign "$(dev $ID.preserve "$R/bin/engine")"
sign "$(dev $ID.control-check.other "$R/bin/other")"
sign "codesign --force --timestamp=none --identifier $ID.preserve.app --sign $IDENTITY $R/bin/plain"
sign "codesign --force --sign - --identifier $ID.preserve.app $R/bin/adhoc"
run "codesign --display --verbose=4 $R/bin/pledge"
TEAM=$(sed -n 's/^TeamIdentifier=//p' "$WORK/out" | head -n 1)
[ -n "$TEAM" ] || differ "codesign says no TeamIdentifier for pledge: the identity is not a Developer ID Application one"
expect "flags=0x10000(runtime)"
finish
[ "$DIFFS" = 0 ] || stop "the signatures are not what the check needs"
fi

if in_phase check; then
# -- 4 pledge serve ------------------------------------------------------------------------------------------------------------
begin 4 "pledge serve, as a release's, with a state directory and a socket directory of this run"
say "+ $R/bin/pledge serve --state-dir $R/state --socket-dir $R/run   (in the background, standard error in $R/serve.log)"
"$R/bin/pledge" serve --state-dir "$R/state" --socket-dir "$R/run" < /dev/null > "$R/serve.out" 2> "$R/serve.log" &
SERVER=$!
n=0
while [ "$n" -lt "$((2 * HANG_GUARD))" ] && ! grep -q "pledge: control socket:" "$R/serve.log" 2> /dev/null; do
  kill -0 "$SERVER" 2> /dev/null || break
  sleep 0.5; n=$((n + 1))
done
cat "$R/serve.log" >> "$RECORD"; cat "$R/serve.log"
kill -0 "$SERVER" 2> /dev/null || stop "pledge serve ended: the lines above say why"
grep -q "pledge: control socket: only programs signed by team $TEAM may use it" "$R/serve.log" \
  || { grep "pledge: control socket:" "$R/serve.log" > "$WORK/out"; differ "pledge did not read its own team from its signature; it said: $(said)"; }
n=0; while [ ! -S "$SOCK" ] && [ "$n" -lt "$((4 * HANG_GUARD))" ]; do sleep 0.25; n=$((n + 1)); done
[ -S "$SOCK" ] || differ "no control socket at $SOCK"
finish
[ "$DIFFS" = 0 ] || stop "pledge does not serve as a release's"

# -- 5 who is let in -------------------------------------------------------------------------------------------------------------
begin 5 "who is let in on control.sock"
ask cli status
ok; expect '"record"'; expect '"commands":["status",'
ask app status
ok; expect '"record"'
ask pres status
ok; expect '"commands":["status","keys.list","backup.target"]'; expect '"events":false'
refute '"person"'; refute '"broker"'; refute '"agent_socket"'; refute '"keys":'
ask engine status
refused
for v in other plain adhoc; do
  ask "$v" status
  dropped
done
run "$R/bin/pres via-nc $SOCK status '{}'"; must
dropped
sleep 1
say "+ the lines pledge printed about dropped connections"
grep "a connection was dropped" "$R/serve.log" | tee -a "$RECORD" > "$WORK/out"
[ -s "$WORK/out" ] || differ "pledge said nothing of a dropped connection"
finish

# -- 6 what preserve's app may say ------------------------------------------------------------------------------------------------
begin 6 "what preserve's app and its engine may say"
ask pres keys.list
ok; expect '"keys":[]'
for name in record programs.list events.subscribe jobs.list; do
  ask pres "$name"
  refused
done
ask pres programs.admit '{"program":"/bin/sh","scope":"generally"}'
refused
ask pres keys.create '{"purpose":"shared"}'
refused
ask pres keys.create "{\"purpose\":\"bound\",\"program\":\"signed:$TEAM:$ID.other\",\"user\":\"u1\",\"host_key\":\"SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w\"}"
refused
ask pres keys.create '{"purpose":"bound","program":"/usr/bin/ssh","user":"u1","host_key":"SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w"}'
refused
ask pres keys.create "{\"purpose\":\"bound\",\"program\":\"signed:$TEAM:$ID.preserve\",\"user\":\"u1\",\"host_key\":\"SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w\"}"
refused
ask pres backup.target
expect '"error":"no-backup"'
for name in backup.target keys.list record; do
  ask engine "$name"
  refused
done
ask engine keys.create "{\"purpose\":\"bound\",\"program\":\"signed:$TEAM:$ID.preserve\",\"user\":\"u1\",\"host_key\":\"SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w\"}"
refused
finish

# -- 7 what pledge's own programs may say ----------------------------------------------------------------------------------------
begin 7 "what pledge's own programs may say"
ask cli record
ok; expect '"entries":['
ask app jobs.list
ok; expect '"jobs":[]'
ask cli events.subscribe
ok; expect '"seq":'
ask cli keys.create '{"purpose":"bound","program":"/usr/bin/ssh","user":"u1","host_key":"SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w"}'
expect '"error":"bad-arguments"'
ask cli keys.list
ok; expect '"keys":[]'
ask cli backup.target
expect '"error":"no-backup"'
finish

# -- 8 what is left ---------------------------------------------------------------------------------------------------------------
begin 8 "pledge is ended and nothing of the run is left"
end_server
sleep 1
LEFT=$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)
[ -z "$LEFT" ] || differ "processes of the run are still there: $(echo $LEFT)"
finish
fi

summary
if [ "$DIFFS" != 0 ]; then leave 1; fi
case "$PHASE" in
  build) DONE=build NEXT=sign KEEP=1 ;;
  sign) DONE=sign NEXT=check KEEP=1 ;;
esac
leave 0
