#!/bin/sh
# The operator's hand check of who pledge takes a program to be, on a Mac, as one run: what Security.framework and libproc say
# of real processes (the code signature, the hardened runtime, the chain of parents), read by the code `pledge serve` uses and
# shown line by line. One record of it. The rules that choose and name the program from what is read are tested in the
# Linux guest against a model; this shows that the model is what a Mac says. The operator's, on a Mac, in a terminal of the
# logged-in session (not over ssh), in the checkout that is on the commit to check, with a Developer ID Application identity
# in the login keychain, from the root of the checkout:
#   sh crates/p-ledge/mac/hand-test/identity-run.sh
#   sh crates/p-ledge/mac/hand-test/identity-run.sh --undo
# It takes no value: the commit is the checkout's own (shown in step 1; the run stops where tracked files differ), and the
# identity is the one Developer ID Application identity of the keychain (with several, one question asks for its number).
# --commit and --identity name them for a test.
#
# In parts, so that every signature falls into the time a person is there and the rest runs unattended:
#   sh crates/p-ledge/mac/hand-test/identity-run.sh --phase build    steps 1 and 2; asks nothing
#   sh crates/p-ledge/mac/hand-test/identity-run.sh --phase sign     steps 1 and 3: every signature, so every prompt of the keychain
#   sh crates/p-ledge/mac/hand-test/identity-run.sh --phase check    steps 1 and from 4 on; signs nothing, asks nothing
# build and sign keep the run's directory for the next part, each with its own record. A part that stops, and check at its
# end, takes it away.
# Exit code: 0 every step as expected or to see, or the undo is done; 1 a step differed, the run stopped or something is left;
# 2 it could not start.
#
# `codesign` may ask for the keychain's password before it uses the identity's key (four signatures here): answer Allow, never
# Always Allow. Whether it asked or not, the run goes on; a signature that took longer than 3 seconds is listed as probably
# having waited for it. The team of the identity is read from the signatures made and appears in the record only.
#
# The steps, each with what it runs; the program in them is the example `program-identity` of p-ledge, built into a directory
# of this run and copied once for each signature:
#   1 the checkout is on COMMIT, tracked files unchanged:   git rev-parse HEAD; git diff --quiet HEAD
#   2 the build:  cargo build -p p-ledge --example program-identity --target-dir $R/target
#   3 the signatures, five programs:
#       adhoc    codesign --force --sign - --identifier ID.adhoc
#       dev      codesign --force --options runtime --timestamp=none --identifier ID.dev --sign $IDENTITY
#       plain    as dev, without --options runtime, identifier ID.plain
#       open     as dev, with the entitlement get-task-allow, identifier ID.open
#       other    as dev, identifier ID.other
#       (on an Intel Mac also `unsigned`: codesign --remove-signature; an arm64 program without a signature is not started)
#   4 each program run as `program-identity self` says, in words on the lines it prints:
#       adhoc  signing=ad-hoc, a hash, reach=generally, name=adhoc:HASH:PATH
#       dev    signing=developer-id, the team, runtime=yes valid=yes debugged=no letting-in=-, reach=generally, name=signed:TEAM:ID.dev
#       plain  runtime=no, reach=once (it is signed without the hardened runtime)
#       open   letting-in=com.apple.security.get-task-allow, reach=once (a debugger or an entitlement lets other code into it)
#       other  the same team, name=signed:TEAM:ID.other, which is not dev's
#   5 chains, with /bin/sleep, a tool of Apple's, started by each: `program-identity child /bin/sleep 30`
#       by dev    hop 0 signing=apple, hop 1 dev, reach=generally, lower=apple:..., name=signed:TEAM:ID.dev
#       by plain  reach=once (it is signed without the hardened runtime), name=signed:TEAM:ID.plain
#       by adhoc  reach=generally, name=adhoc:...
#       a sleep whose parent ended (the hole): `program-identity pid PID` says reaches-launchd yes and reach=once (it is a tool
#       of Apple's...): a child of launchd is not told from an orphan
#   6 the chain of this terminal, to see: `program-identity pid $$`: each link and whether a link above the shell (login,
#     which runs as root) could be read
#   7 nothing of the run is left
# WHAT THIS DOES NOT SHOW: a process that is exec'd or re-parented between the connection and the read; a program with its
# own SSH implementation; the dialog, which is not built; a signature of another kind than these (a development certificate,
# the App Store). The identity is read when the connection is accepted. Valid for the commit it names.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
. "$HERE/found.sh" || exit 2
ID=de.c-it-work.procession.identity-check
WORDS_PLAIN='reach=once (it is signed without the hardened runtime)'
WORDS_OPEN='reach=once (a debugger or an entitlement lets other code into it)'
WORDS_APPLE="reach=once (it is a tool of Apple's"

usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/identity-run.sh [--phase build|sign|check]
      builds the example program-identity, signs five copies of it, and looks at what pledge reads of them and of their
      children. It makes no key, installs nothing and keeps nothing but its record
  sh crates/p-ledge/mac/hand-test/identity-run.sh --undo
      takes away what an earlier run left that this script made, and says what is still there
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
STATE=$RECORDS/identity.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

# ours DIR: whether DIR is a directory this script makes. On a Mac the temporary directory's real path is not the one
# TMPDIR names.
ours() {
  real=$(cd "${TMPDIR:-/tmp}" 2> /dev/null && pwd -P)
  case "$1" in */../*|*/..) return 1 ;; esac
  case "$1" in "${TMPDIR:-/tmp}"/identity-run.*|"${real%/}"/identity-run.*|/tmp/identity-run.*) return 0 ;; esac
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
      [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/identity-run.sh --undo"
      MADE=$HEAD_NOW ;;
    sign|check)
      before=build; [ "$PHASE" = sign ] || before=sign
      [ -f "$STATE" ] || refuse "nothing is kept of an earlier part: sh crates/p-ledge/mac/hand-test/identity-run.sh --phase build first"
      [ "$(kept DONE)" = "$before" ] || refuse "--phase $PHASE follows --phase $before, which has not ended well here; sh crates/p-ledge/mac/hand-test/identity-run.sh --undo, then --phase build"
      R=$(kept R) MADE=$(kept COMMIT) TEAM=$(kept TEAM)
      { ours "$R" && [ -d "$R" ]; } || refuse "the directory of the earlier part is not there: sh crates/p-ledge/mac/hand-test/identity-run.sh --undo"
      # Refused, not stopped: what was built and signed stays until the checkout is that commit again.
      [ "$HEAD_NOW" = "$MADE" ] || refuse "what is kept was made of $MADE and this checkout is on $HEAD_NOW: check that commit out, or sh crates/p-ledge/mac/hand-test/identity-run.sh --undo"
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

RECORD=$RECORDS/identity-$(date -u +%Y%m%dT%H%M%SZ)-$$.log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
if [ -z "$R" ]; then
  WORK=$(mktemp -d "${TMPDIR:-/tmp}/identity-run.XXXXXX") || refuse "cannot make a temporary directory"
  # The real path: what proc_pidpath says of a program is the real one, and the names the check looks for hold it.
  R=$(cd "$WORK" && pwd -P) || refuse "cannot read the temporary directory's path"
fi
WORK=$R
: > "$WORK/verdicts"

STARTED=0 STEP='' DIFF=0 DIFFS=0 RC=0

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  kill_children
  if [ "$KEEP" = 1 ]; then
    save
    say "kept for the next part: $R"
    say "next: sh crates/p-ledge/mac/hand-test/identity-run.sh --phase $NEXT"
  else
    rm -rf "$WORK"
    if [ -z "$(pgrep -f "$R/" 2> /dev/null | grep -vx "$$" || true)" ]; then rm -f "$STATE"; else say "STILL THERE: a process under $R; sh crates/p-ledge/mac/hand-test/identity-run.sh --undo"; fi
  fi
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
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
# expect_hop N WORDS: the line of link N holds WORDS.
expect_hop() { grep -F -- "hop $1 " "$WORK/out" | grep -qF -- "$2" || differ "expected link $1 to say \"$2\"; it said: $(said)"; }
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

# who VARIANT: the example, run as a program signed so, says of itself.
who() { run "$R/bin/$1 self"; must; }

# -- 1 the checkout ----------------------------------------------------------------------------------------------------
[ -n "$TARGET" ] || TARGET=$R/target
EXAMPLE=$TARGET/debug/examples/program-identity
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
run "cd $ROOT && cargo build -p p-ledge --example program-identity --target-dir $TARGET"; must
mkdir -p "$R/bin" || stop "cannot make $R/bin"
[ -x "$EXAMPLE" ] || stop "the build made no $EXAMPLE"
finish
fi

if in_phase sign; then
# -- 3 the signatures -----------------------------------------------------------------------------------------------------
begin 3 "the signatures"
run "security find-identity -v -p codesigning"
has "$IDENTITY" || differ "the identity $IDENTITY is not among the valid ones"
has "Developer ID Application" || differ "no Developer ID Application identity is listed"
for v in adhoc dev plain open other; do cp "$EXAMPLE" "$R/bin/$v" || stop "cannot copy the example"; done
cat > "$R/open.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
PLIST
sign "codesign --force --sign - --identifier $ID.adhoc $R/bin/adhoc"
sign "codesign --force --options runtime --timestamp=none --identifier $ID.dev --sign $IDENTITY $R/bin/dev"
sign "codesign --force --timestamp=none --identifier $ID.plain --sign $IDENTITY $R/bin/plain"
sign "codesign --force --options runtime --timestamp=none --entitlements $R/open.plist --identifier $ID.open --sign $IDENTITY $R/bin/open"
sign "codesign --force --options runtime --timestamp=none --identifier $ID.other --sign $IDENTITY $R/bin/other"
run "codesign --display --verbose=4 $R/bin/dev"
TEAM=$(sed -n 's/^TeamIdentifier=//p' "$WORK/out" | head -n 1)
[ -n "$TEAM" ] || differ "codesign says no TeamIdentifier for dev: the identity is not a Developer ID Application one"
expect "flags=0x10000(runtime)"
finish
[ "$DIFFS" = 0 ] || stop "the signatures are not what the check needs"
fi

if in_phase check; then
# -- 4 each program on its own -----------------------------------------------------------------------------------------------
begin 4 "each program says who it is"
who adhoc
expect_hop 0 "signing=ad-hoc"; expect_hop 0 "identifier=$ID.adhoc"; expect "who reach=generally lower=- name=adhoc:"; expect ":$R/bin/adhoc"
expect "reaches-launchd yes"
who dev
expect_hop 0 "signing=developer-id"; expect_hop 0 "team=$TEAM"; expect_hop 0 "runtime=yes valid=yes debugged=no letting-in=-"
expect "who reach=generally lower=- name=signed:$TEAM:$ID.dev"
who plain
expect_hop 0 "runtime=no"; expect "$WORDS_PLAIN"; expect "name=signed:$TEAM:$ID.plain"
who open
expect_hop 0 "letting-in=com.apple.security.get-task-allow"; expect "$WORDS_OPEN"
who other
expect "name=signed:$TEAM:$ID.other"
has "name=signed:$TEAM:$ID.dev" && differ "other and dev are named alike"
if [ "$(uname -m)" = x86_64 ]; then
  cp "$EXAMPLE" "$R/bin/unsigned" && run "codesign --remove-signature $R/bin/unsigned" && who unsigned
  expect_hop 0 "signing=unsigned"; expect "reach=once (it is not signed"
else
  see "unsigned not run: an arm64 program without a signature is not started by the system"
fi
finish

# -- 5 chains ----------------------------------------------------------------------------------------------------------------
begin 5 "chains with /bin/sleep, a tool of Apple's"
run "$R/bin/dev child /bin/sleep 30"; must
expect_hop 0 "signing=apple"; expect_hop 1 "identifier=$ID.dev"; expect "who reach=generally lower=apple:"; expect "name=signed:$TEAM:$ID.dev"
run "$R/bin/plain child /bin/sleep 30"; must
expect "$WORDS_PLAIN"; expect "name=signed:$TEAM:$ID.plain"
run "$R/bin/adhoc child /bin/sleep 30"; must
expect "who reach=generally lower=apple:"; expect "name=adhoc:"
say "+ a sleep whose parent ended: sh -c '/bin/sleep 30 & echo \$!'"
ORPHAN=$(sh -c '/bin/sleep 30 > /dev/null 2>&1 & echo $!')
sleep 1
run "$R/bin/dev pid $ORPHAN"
kill "$ORPHAN" 2> /dev/null
must
expect "reaches-launchd yes"; expect "$WORDS_APPLE"
see "a child of launchd and an orphan are alike: that is the hole the SPEC names; the sleep above names no program above it"
finish

# -- 6 this terminal -----------------------------------------------------------------------------------------------------------
begin 6 "the chain of this terminal, to see"
run "$R/bin/dev pid $$"; must
unread=$(grep -c ' unreadable' "$WORK/out" || true)
see "links of the chain of this shell: $(grep -c '^hop ' "$WORK/out"), of which unreadable: $unread; reaches-launchd: $(sed -n 's/^reaches-launchd //p' "$WORK/out")"
[ "$unread" = 0 ] || see "an unreadable link is a hole of the chain: which one it is, is in the lines above (pid and no signature)"
finish

# -- 7 what is left --------------------------------------------------------------------------------------------------------------
begin 7 "nothing of the run is left"
LEFT=$(pgrep -f "$R/bin/" 2> /dev/null | grep -vx "$$" || true)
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
