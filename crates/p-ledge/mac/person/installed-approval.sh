#!/bin/sh
# The key holder's run against the installed package, as one command. The person's hand script: it reads what the run
# needs and stops at the first thing that differs, with nothing made; it runs `sh hand-test/run.sh --installed` from a
# throwaway checkout of this repository at the revision the installed pledge was built from, so that the person's own
# checkout is never switched, never built in and no obstacle when it is dirty; and at every end, Ctrl-C included, it removes
# that checkout, reads the pledge serves again and compares them with what it read before. On a Mac, in Terminal of the
# logged-in account (not over ssh), from the root of any checkout of this repository that has the installed release's commit:
#
#   sh crates/p-ledge/mac/person/installed-approval.sh                  steps 24, 28, 29 and 30a of the first approval
#   sh crates/p-ledge/mac/person/installed-approval.sh --steps 30a      only those named, with commas between
#
# WHAT IT DOES, in this order. It stops at the first line that differs; up to the run itself it changes nothing.
#   1. Reads: `/usr/local/bin/pledge --version` (the release, and the commit it was built from: that commit decides the
#      throwaway checkout; the repository must have it, else bring it up to date first); every running `pledge serve` with its
#      account, start and command (recorded; a serve of this account whose --state-dir lies under a temporary directory is
#      a leftover of an earlier run of this kind: refused, and named); the package's two key holder services (both must be
#      printed by launchctl print, running or not); the names in this account's state directory (names only: no file is
#      read) and from them the case in words; that no earlier run of this kind left its state file.
#      Its own account state beyond that (the site's name in config.json, the package's serve service, the other
#      accounts) is `site-account.sh check --other NAME` of this directory; this script does not repeat it.
#   2. Makes a clone of this repository that shares its objects (nothing in this repository is written), checked out at that
#      commit, in a new directory under the temporary directory; run.sh --installed builds ask-pledge there
#      (`cargo build --release -p p-ledge --example ask-pledge`, a cold build of its dependencies, in the clone's own target/;
#      35 seconds on a 24-core Linux guest, not measured on a Mac).
#   3. Runs `sh hand-test/run.sh --installed` in it, with its own questions and its own record untouched.
#   4. At every end: if the run left its state file, the same checkout's `run.sh --undo`; then the clone is removed, the
#      serves are read again and compared with step 1 (the same serves, none more), and the paths of run.sh's record and of
#      this script's log are printed.
#
# WHAT IT CHANGES: run.sh --installed's own (the keys it makes in the package's key holder in this person's group, and
# retires; its record), the temporary clone, and its own log. It reads no key, no token and no file of the state directory;
# it prints names, never contents. It never runs sudo.
# A serve of this account's own (a release before the package) stays as it is: the run goes beside it with a state directory
# and a socket directory of its own and ends only its own serve. A prompt or window that the run did not announce comes from
# a serve of the person's own and is theirs to answer as always.
#
# Log: ~/procession-archives/hand-checks/installed-wrapper-<UTC time>.log (0600), one per run; run.sh's record
# installed-approval-<UTC time>.log lies beside it. Its last line is one RESULT line.
# Exit code: 0 the run ended 0, the serves are the same and nothing is left; 1 something differed or the run was stopped;
# 2 it could not start (nothing was made).
set -u
umask 077
LC_ALL=C
export LC_ALL
unset CDPATH
ORIG_PATH=$PATH
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH

PLEDGE=/usr/local/bin/pledge
HOLDER_ID=de.c-it-work.procession.pledge.holder
USAGE='usage, from the root of a checkout of this repository: sh crates/p-ledge/mac/person/installed-approval.sh [--steps LIST]'

STEPS=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --steps)
      [ "$#" -ge 2 ] || { echo "STOP: --steps needs the steps, with commas between" >&2; echo "RESULT: not started: --steps needs the steps" ; exit 2; }
      STEPS=$2
      shift 2 ;;
    -h | --help) echo "$USAGE"; exit 0 ;;
    *) echo "$USAGE" >&2; echo "RESULT: not started: an argument this script does not have: $1"; exit 2 ;;
  esac
done

LOG='' WORK='' ENDED=0 RUNNING=0 INTERRUPTED=0

say() {
  printf '%s\n' "$*"
  [ -z "$LOG" ] || printf '%s\n' "$*" >> "$LOG"
}
refuse() {
  echo "STOP: $*" >&2
  echo "RESULT: not started: $*"
  ENDED=1
  [ -z "$WORK" ] || rm -rf -- "${WORK:?}"
  exit 2
}

# remove_work: the clone and everything this run made in the temporary directory.
remove_work() {
  [ -z "$WORK" ] || rm -rf -- "${WORK:?}"
  WORK=''
}
# finish CODE TEXT: the one RESULT line, as the last line.
finish() {
  code=$1
  shift
  trap '' INT TERM HUP
  ENDED=1
  remove_work
  [ -z "$LOG" ] || say "log: $LOG"
  if [ "$code" = 0 ]; then say "RESULT: $*"; else say "RESULT: stopped: $*"; fi
  exit "$code"
}
stop() {
  say "STOP: $*"
  finish 1 "$*"
}
on_signal() {
  if [ "$RUNNING" = 1 ]; then
    # run.sh has the same signal from the terminal and ends itself: wait for it, then clean up below.
    INTERRUPTED=1
    return
  fi
  say ''
  say "interrupted"
  finish 1 "interrupted by the person (Ctrl-C or a signal)"
}
on_exit() {
  if [ "$ENDED" = 0 ]; then
    ENDED=1
    remove_work
    echo "RESULT: stopped: the script ended without its own result line (a command it relies on failed): see ${LOG:-the terminal}"
  fi
}
trap on_signal INT TERM HUP
trap on_exit EXIT

# -- what must hold before anything is made -------------------------------------------------------------------------------------
[ -z "${CLAUDECODE:-}" ] || refuse "this is an agent session (CLAUDECODE is set): this is the person's, in their own terminal"
[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
case "${HOME:-}" in /*) ;; *) refuse "HOME is not set" ;; esac
[ -d "$HOME" ] || refuse "HOME is not a directory"
[ -t 0 ] && [ -t 1 ] || refuse "this needs a terminal (not a pipe, not ssh): run it in Terminal"
[ -z "${SSH_CONNECTION:-}" ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
for tool in git ps awk sed grep cut tr ls date mkdir rm mktemp sort uniq launchctl id uname wc cat head diff comm env sh; do
  command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
done
if [ -n "$STEPS" ]; then
  case "$STEPS" in *[!0-9a-z,]* | ,* | *, | *,,*) refuse "--steps takes steps with commas between, for example 30a or 24,28: $STEPS" ;; esac
fi
[ -x "$PLEDGE" ] || refuse "$PLEDGE is not there: the package of a release is not installed"
SELF_DIR=$(cd "$(dirname "$0")" && pwd -P) || refuse "cannot find this script"
ROOT=$(cd "$SELF_DIR/../../../.." && pwd -P) || refuse "cannot find the repository this script lies in"
[ "$(git -C "$ROOT" rev-parse --show-toplevel 2> /dev/null)" = "$ROOT" ] || refuse "$ROOT is no git checkout of this repository"
ME=$(id -un)
UID_N=$(id -u)
STATE="$HOME/Library/Application Support/pledge"
RECORDS=$HOME/procession-archives/hand-checks
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
chmod 700 "$HOME/procession-archives" "$RECORDS" 2> /dev/null || :
LOG=$RECORDS/installed-wrapper-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$LOG" ] || refuse "$LOG is there already: start again"
: > "$LOG" || refuse "cannot write $LOG"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/installed-approval.XXXXXX") || refuse "cannot make a temporary directory"
case "$WORK" in *[!A-Za-z0-9._/@+-]*) refuse "run.sh does not take a checkout under this path: $WORK" ;; esac
say "installed-approval, account $ME, $(date -u '+%Y-%m-%d %H:%M:%S') UTC"
say "repository: $ROOT"

# -- 1. read ----------------------------------------------------------------------------------------------------------------------
# serves: one line per running `pledge serve`: pid, uid, start (five words), then the command.
serves() {
  ps -axo pid=,uid=,lstart=,command= | awk '$8 ~ /(^|\/)pledge$/ && $9 == "serve" { $1 = $1; print }'
}
# leftover_serves: of serves of this account, those whose --state-dir lies under a temporary directory.
leftover_serves() {
  awk -v me="$UID_N" -v tmp="${TMPDIR:-/tmp}" '
    $2 == me {
      for (i = 8; i <= NF; i++) {
        v = ""
        if ($i == "--state-dir") v = $(i + 1)
        else if ($i ~ /^--state-dir=/) { v = $i; sub(/^--state-dir=/, "", v) }
        if (v == "") continue
        if (v ~ /^(\/private)?\/tmp\// || v ~ /^(\/private)?\/var\/folders\// || (tmp != "" && index(v, tmp) == 1)) { print; break }
      }
    }' "$1"
}
serve_text() {
  echo "$1" | awk '{ printf "pledge serve pid %s of uid %s since %s %s %s %s %s: ", $1, $2, $3, $4, $5, $6, $7
                    for (i = 8; i <= NF; i++) printf "%s%s", $i, (i < NF ? " " : "") }'
}

# 1a. the installed release and the commit it was built from
version=$("$PLEDGE" --version 2> /dev/null | head -n 1)
say "check: installed: ${version:-not read}"
REV12=$(printf '%s\n' "$version" | sed -n 's/.*built from \([0-9a-f]\{12\}\))$/\1/p')
[ -n "$REV12" ] || stop "$PLEDGE --version says '${version}', which does not end in 'built from' and twelve hex digits and ')': a pledge built from a changed tree or from no commit cannot be rebuilt here"
FULL=$(git -C "$ROOT" rev-parse --verify -q "$REV12^{commit}" 2> /dev/null) \
  || stop "this repository ($ROOT) has no commit $REV12, the one the installed pledge was built from: bring the repository up to date first (the sync), then start again"
say "check: the installed pledge was built from $REV12 ($FULL): the throwaway checkout is made at it"

# 1b. every running pledge serve
serves > "$WORK/serves.before" || stop "ps could not be read"
if [ -s "$WORK/serves.before" ]; then
  while IFS= read -r line; do say "check: $(serve_text "$line")"; done < "$WORK/serves.before"
else
  say "check: no pledge serve runs on this Mac"
fi
leftover_serves "$WORK/serves.before" > "$WORK/leftover"
if [ -s "$WORK/leftover" ]; then
  while IFS= read -r line; do say "check: leftover of an earlier run of this kind: $(serve_text "$line")"; done < "$WORK/leftover"
  stop "a pledge serve of this account runs on a state directory under a temporary directory (above): it is a leftover of an earlier run. End it (kill its pid, as written above), then start again"
fi
OWN_SERVES=$(awk -v me="$UID_N" '$2 == me' "$WORK/serves.before" | wc -l | tr -d ' ')

# 1c. the package's two key holder services
for role in asking automatic; do
  if launchctl print "gui/$UID_N/$HOLDER_ID.$role" > "$WORK/holder.$role" 2>&1; then
    say "check: the package's holder service $HOLDER_ID.$role: $(sed -n 's/^[[:space:]]*state = \(.*\)$/state = \1/p' "$WORK/holder.$role" | head -n 1)"
  else
    say "check: the package's holder service $HOLDER_ID.$role: not printed by launchctl print ($(head -n 1 "$WORK/holder.$role"))"
    if [ "$OWN_SERVES" != 0 ]; then
      stop "the service $HOLDER_ID.$role is not loaded. Do NOT log out and in: a pledge serve of this account runs (above), and a new login starts the package's serve, which waits for that one. Nothing was changed. Tell the mayor, with this log: $LOG"
    fi
    stop "the service $HOLDER_ID.$role is not loaded, and no pledge serve of this account runs: log out and in again, then start this again. Nothing was changed"
  fi
done

# 1d. this account's state directory: names only, and the case in words
if [ ! -d "$STATE" ]; then
  members=''
  say "check: state directory: none"
else
  members=$(ls -A "$STATE" 2> /dev/null | tr '\n' ' ')
  say "check: state directory members (names only): ${members:-none}"
fi
if [ -z "$members" ]; then
  say "check: case: no state"
elif [ -e "$STATE/own-keys.json" ]; then
  say "check: case: the package's own state (own-keys.json is there); $OWN_SERVES pledge serve(s) of this account run"
elif [ "$OWN_SERVES" != 0 ]; then
  say "check: case: a state of the release before own-keys.json, with its own serve running ($OWN_SERVES): the run goes beside it and touches nothing of it"
else
  say "check: case: a state of the release before own-keys.json, no serve of this account runs: the run needs none"
fi
for f in installed-approval.state first-approval.state; do
  [ ! -e "$RECORDS/$f" ] || stop "an earlier run left $RECORDS/$f: from the root of the checkout it ran in, sh crates/p-ledge/mac/hand-test/run.sh --undo, then start this again"
done
ls -1 "$RECORDS" 2> /dev/null | grep '^installed-approval-.*\.log$' | sort > "$WORK/records.before"

# -- 2. the throwaway checkout at the installed revision ------------------------------------------------------------------------------
WT=$WORK/checkout
say ""
say "making a throwaway checkout of $ROOT at $REV12 (it shares the objects; nothing in $ROOT is written): $WT"
git clone --quiet --shared --no-checkout -- "$ROOT" "$WT" > "$WORK/clone.out" 2>&1 \
  || { sed 's/^/  | /' "$WORK/clone.out"; stop "git clone failed (above)"; }
git -C "$WT" -c advice.detachedHead=false checkout --quiet --detach "$FULL" > "$WORK/checkout.out" 2>&1 \
  || { sed 's/^/  | /' "$WORK/checkout.out"; stop "git checkout of $REV12 failed (above)"; }
[ "$(git -C "$WT" rev-parse HEAD 2> /dev/null)" = "$FULL" ] || stop "the throwaway checkout is not at $FULL"
RUN_DIR=$WT/crates/p-ledge/mac
[ -f "$RUN_DIR/hand-test/run.sh" ] || stop "the commit $REV12 has no crates/p-ledge/mac/hand-test/run.sh"
grep -q -e '--installed' "$RUN_DIR/hand-test/run.sh" || stop "the run.sh of $REV12 has no --installed"

# -- 3. the run -----------------------------------------------------------------------------------------------------------------------
# What step 4 compares with, held in variables: WORK is gone by then.
BEFORE=$(cat "$WORK/serves.before")
RECORDS_BEFORE=$(cat "$WORK/records.before")
say ""
say "A prompt or window that this run did not announce comes from your own running pledge serve, and is yours to answer as always."
say "running at $REV12: sh hand-test/run.sh --installed${STEPS:+ --steps $STEPS}"
say ""
set -- --installed
[ -z "$STEPS" ] || set -- "$@" --steps "$STEPS"
RUNNING=1
( cd "$RUN_DIR" && exec env PATH="$ORIG_PATH" sh hand-test/run.sh "$@" )
RC=$?
RUNNING=0
trap '' INT TERM HUP
say ""
say "run.sh ended with exit code $RC"

# -- 4. every end -----------------------------------------------------------------------------------------------------------------------
PROBLEMS=''
problem() { say "DIFFERS: $*"; PROBLEMS="${PROBLEMS:+$PROBLEMS; }$*"; }
[ "$RC" = 0 ] || problem "run.sh ended with exit code $RC"
[ "$INTERRUPTED" = 0 ] || problem "Ctrl-C or a signal reached this script during the run"

# What the run left is its state file: the undo of the same checkout, before it is removed.
if [ -e "$RECORDS/installed-approval.state" ]; then
  say "run.sh left $RECORDS/installed-approval.state: its undo, from the same checkout"
  ( cd "$RUN_DIR" && exec env PATH="$ORIG_PATH" sh hand-test/run.sh --undo )
  if [ -e "$RECORDS/installed-approval.state" ]; then
    problem "the undo left $RECORDS/installed-approval.state: from $ROOT/crates/p-ledge/mac, sh hand-test/run.sh --undo"
  fi
fi

# The throwaway checkout is gone.
remove_work
if [ -e "$WT" ]; then
  problem "the throwaway checkout $WT is still there: remove it with rm -rf $WT"
else
  say "the throwaway checkout is removed"
fi

# The serves are read again and compared with step 1: the same, none more.
AFTER=$(serves) || problem "ps could not be read the second time"
if [ "$AFTER" = "$BEFORE" ]; then
  say "serves: the same as before the run ($(printf '%s' "$BEFORE" | grep -c . || :) of them), none more"
else
  printf '%s\n' "$BEFORE" | while IFS= read -r line; do
    [ -z "$line" ] || printf '%s\n' "$AFTER" | grep -Fxq -- "$line" || say "serves: gone since the run: $(serve_text "$line")"
  done
  printf '%s\n' "$AFTER" | while IFS= read -r line; do
    [ -z "$line" ] || printf '%s\n' "$BEFORE" | grep -Fxq -- "$line" || say "serves: new since the run: $(serve_text "$line")"
  done
  problem "the pledge serves are not the ones of step 1 (above)"
fi

# run.sh's record or records, new since step 1.
ls -1 "$RECORDS" 2> /dev/null | grep '^installed-approval-.*\.log$' | sort > "$RECORDS/.installed-wrapper.$$" || :
NEW=$(printf '%s\n' "$RECORDS_BEFORE" | sort | comm -13 - "$RECORDS/.installed-wrapper.$$")
rm -f -- "$RECORDS/.installed-wrapper.$$"
if [ -n "$NEW" ]; then
  for f in $NEW; do say "run.sh's record: $RECORDS/$f"; done
else
  say "run.sh made no record (it did not start: its own words are above)"
fi

if [ -n "$PROBLEMS" ]; then finish 1 "$PROBLEMS"; fi
finish 0 "installed-approval: run.sh --installed at $REV12 ended 0, its checkout is removed, the pledge serves are the same as before"
