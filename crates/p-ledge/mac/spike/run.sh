#!/bin/sh
# Runs the spike of the key holder over XPC, its notarized step and the experiment on the data protection keychain,
# compares each step with its table and writes the record of the hand check
# (../../adr/mac-holder-binds-each-request-to-pledge.md, "The run as one script"). The operator's, on a Mac, in a
# terminal of the logged-in session, from crates/p-ledge/mac:
#   sh spike/run.sh --commit COMMIT [--spike-id ID] [--notary-profile NAME] [--profile PATH]
#   sh spike/run.sh --experiment-only --commit COMMIT [--spike-id ID] [--profile PATH]
#   sh spike/run.sh --undo [--spike-id ID]
# Exit code: 0 the run or the undo reached its end; 1 it stopped, or the undo left something; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL
# The system's tools only, never one of the same name from a directory of the account.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
# Nothing of the caller's environment decides what make builds.
unset SWIFTC SWIFTFLAGS MAKEFLAGS MFLAGS MAKEFILES TEAM_ID SPIKE_ID PROFILE CDPATH

TTY=/dev/tty
ONLINE_URL=https://www.apple.com
# The spike's programs by their paths: the record's name and SPIKE_ID may hold "xpc-spike" as well.
PROCESSES='/xpc-spike-(listen|send)'
ITEMS="xpc-spike xpc-spike-move xpc-spike-dp xpc-spike-moved xpc-spike-enclave"
# What the run depends on, from crates/p-ledge/mac: this script and what it runs against (the spike's sources and
# property lists, the Makefile, the two sources the Makefile compiles into the spike). The run reads nothing else of
# the checkout. HEAD may be ahead of --commit only while these are unchanged.
DEPENDS="spike Makefile src/BuildSignature.swift src/Caller.swift"

usage() {
  cat <<'USAGE'
usage, from crates/p-ledge/mac:
  sh spike/run.sh --commit COMMIT [--spike-id ID] [--notary-profile NAME] [--profile PATH]
      the spike (steps 1 to 13), the notarized step (N1 to N8) and the experiment (E1 to E13)
  sh spike/run.sh --experiment-only --commit COMMIT [--spike-id ID] [--profile PATH]
      the experiment alone
  sh spike/run.sh --undo [--spike-id ID]
      removes what an interrupted run left, and says what it removed
  --commit COMMIT         the commit this script and what it runs against were last changed for. HEAD must be that
                          commit, or descend from it with those paths unchanged, and the checkout clean. HEAD is the
                          commit of the run
  --spike-id ID           the identifier of this spike, in reverse-DNS form
  --notary-profile NAME   the notary profile in the login keychain
  --profile PATH          the provisioning profile for the App ID ID.listener; '' for no experiment
A value that is not given is asked for on the terminal before any step runs.
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=full COMMIT='' ID_ARG='' NOTARY='' PROF='' PROF_GIVEN=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
    --spike-id) [ "$#" -ge 2 ] || refuse "--spike-id needs an identifier"; ID_ARG=$2; shift 2 ;;
    --notary-profile) [ "$#" -ge 2 ] || refuse "--notary-profile needs a name"; NOTARY=$2; shift 2 ;;
    --profile) [ "$#" -ge 2 ] || refuse "--profile needs a path, or ''"; PROF=$2 PROF_GIVEN=1; shift 2 ;;
    --experiment-only) [ "$MODE" = full ] || refuse "one of --experiment-only and --undo"; MODE=experiment; shift ;;
    --undo) [ "$MODE" = full ] || refuse "one of --experiment-only and --undo"; MODE=undo; shift ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; refuse "an argument this script does not have: $1" ;;
  esac
done
if [ "$MODE" != undo ]; then
  case "$COMMIT" in
    '') usage >&2; refuse "--commit is required: the commit the script and what it runs against were last changed for" ;;
    *[!0-9a-f]*) refuse "--commit takes a commit's hash: $COMMIT" ;;
  esac
  [ "${#COMMIT}" -ge 7 ] || refuse "--commit takes at least seven digits of the hash"
fi
[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
case "${HOME:-}" in /*) ;; *) refuse "HOME is not set" ;; esac

CALLED_FROM=$(pwd)
MAC=$(cd "$(dirname "$0")/.." && pwd -P) || refuse "cannot find crates/p-ledge/mac"
cd "$MAC" || refuse "cannot enter $MAC"
case "$MAC" in *[[:space:]\'\"\$\&\|]*) refuse "make cannot build in a path with a blank or one of ' \" \$ & |: $MAC" ;; esac

RECORDS=$HOME/procession-archives/hand-checks
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
LOG=$RECORDS/xpc-spike-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$LOG" ] || refuse "$LOG is there already: start again"
( umask 077; : > "$LOG" ) || refuse "cannot write $LOG"
T=$(mktemp -d "${TMPDIR:-/tmp}/spike-run.XXXXXX") || refuse "cannot make a temporary directory"
: > "$T/verdicts"

HEAD_NOW='' NAMED=''
STARTED=0 STEP='' T0=0 PLAN='' RAN=' ' Q1='' EXPERIMENT='not run (the run stopped before it)' NET_OFF=0 UNSHOWN=''
RC=0 FIRST='' M=0
BUILD=$MAC/build

# -- what is printed: on the terminal and in the record -----------------------------------------------------------------
say() { printf '%s\n' "$*" >> "$LOG"; printf '%s\n' "$*"; }
quote() { sed 's/^/  | /' "$1" | tee -a "$LOG"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  rm -rf "$T"
  say "the record, to send back:"
  say "$LOG"
  exit "$1"
}

# stop WORDS: before any step.
stop() {
  say "STOP: $*"
  say "NOT DONE: nothing was run"
  leave 1
}

# fail WORDS: a STOP, before the steps or among them.
fail() {
  [ "$STARTED" = 1 ] || stop "$*"
  say "STOP: $*"
  abandon
}

shown() {
  for a in "$@"; do
    case "$a" in
      ''|*[!A-Za-z0-9_./:=@+-]*) printf " '%s'" "$a" ;;
      *) printf ' %s' "$a" ;;
    esac
  done
}

# run COMMAND...: names it, runs it, shows what it prints as it comes; RC its status, FIRST its first line, all in $T/out.
run() {
  say "+$(shown "$@")"
  : > "$T/out"
  echo 255 > "$T/rc"
  { "$@" < /dev/null 2>&1; echo "$?" > "$T/rc"; } | tee -a "$LOG" "$T/out"
  [ -z "$(tail -c 1 "$T/out")" ] || say ""
  RC=$(cat "$T/rc")
  FIRST=$(head -n 1 "$T/out")
  say "(exit $RC)"
}

# ask PROMPT: ANSWER is what was typed.
ask() {
  say "$1"
  ANSWER=''
  read -r ANSWER <&3 || fail "no answer can be read from the terminal"
  printf 'answer: %s\n' "$ANSWER" >> "$LOG"
}

# -- steps ----------------------------------------------------------------------------------------------------------------
begin() {
  STEP=$1
  T0=$(date +%s)
  say ""
  say "== $1. $2"
}

end() {
  say "($(($(date +%s) - T0)) s)"
  say "$1"
  printf '%s: %s\n' "$STEP" "$1" >> "$T/verdicts"
  RAN="$RAN$STEP "
  STEP=''
}

ok() { end "as expected"; }
see() { end "to see: $*"; }
q1a() { Q1=a; say "Q1: a: $*"; end "Q1: a ($STEP)"; }

back() {
  [ "$EXPERIMENT" != 'not finished' ] || EXPERIMENT='back to the designer'
  end "BACK TO THE DESIGNER: $STEP, $*"
  abandon
}

skip() {
  printf '%s: not run (%s)\n' "$1" "$2" >> "$T/verdicts"
  RAN="$RAN$1 "
}

summary() {
  say ""
  say "== result"
  say "commit of the run (HEAD): $HEAD_NOW"
  say "commit named (--commit): $NAMED"
  quote "$T/verdicts"
  [ -z "$UNSHOWN" ] || say "$UNSHOWN"
  case "$MODE:$Q1" in
    experiment:*) say "Q1: not run (--experiment-only)" ;;
    *:a) say "Q1: a" ;;
    *:c) say "Q1: c with notarized" ;;
    *) say "Q1: not decided" ;;
  esac
  if [ -z "$PROF" ]; then
    say "experiment: not run (no profile)"
  else
    say "experiment: $EXPERIMENT"
  fi
  say "A dialog or prompt this script did not announce is not in the record: say so when you send it."
}

# abandon: ends a run whose steps began: the undo, what was not run, status 1.
abandon() {
  trap '' HUP INT TERM
  STARTED=0
  rest=''
  for s in $PLAN; do
    case "$RAN" in *" $s "*) ;; *) rest="$rest $s" ;; esac
  done
  undo
  summary
  say "NOT DONE:${rest:- nothing}"
  leave 1
}

interrupted() {
  trap '' HUP INT TERM
  fail "interrupted${STEP:+ in step $STEP}"
}

ended() {
  if [ "$STARTED" = 1 ]; then fail "the script ended by itself, which is its fault"; fi
  rm -rf "$T"
}

# -- the undo -------------------------------------------------------------------------------------------------------------
removed() { REMOVED="$REMOVED
  $1"; }

unload() {
  if launchctl print "$1" > /dev/null 2>&1; then
    run launchctl bootout "$1"
    [ "$RC" != 0 ] || removed "the job $1"
  else
    say "not loaded: $1"
  fi
}

undo() {
  say ""
  say "== undo"
  REMOVED=''
  if launchctl print "$SPIKE" 2> /dev/null | grep -qF "$APP/Contents/MacOS/xpc-spike-listen" && [ -x "$CS" ]; then
    run "$CS" cleanup
    case "$FIRST" in "answered: cleaned: 0 "*) ;; "answered: cleaned: "*) removed "${FIRST#answered: cleaned: } by the bundled listener" ;; esac
  fi
  # A listener left stopped takes no signal to end until it goes on.
  launchctl kill SIGCONT "$SPIKE" > /dev/null 2>&1
  unload "$SPIKE"
  unload "$NSPIKE"
  sleep 1
  if pgrep -f "$PROCESSES" > /dev/null 2>&1; then
    run pgrep -fl "$PROCESSES"
    run pkill -f "$PROCESSES"
    [ "$RC" != 0 ] || removed "processes of the spike"
    sleep 1
  fi
  for s in xpc-spike-move xpc-spike; do
    run security delete-generic-password -s "$s" -a probe
    [ "$RC" != 0 ] || removed "the keychain item $s"
  done
  if [ -f "$SLOG" ]; then
    say "-- build/spike.log, whole:"
    quote "$SLOG"
  fi
  if [ -e "$BUILD" ]; then
    run make clean
    [ -e "$BUILD" ] || removed "$BUILD"
  fi
  say "removed:${REMOVED:- nothing}"
  LEFT=''
  for j in "$SPIKE" "$NSPIKE"; do
    ! launchctl print "$j" > /dev/null 2>&1 || LEFT="$LEFT the job $j;"
  done
  ! pgrep -f "$PROCESSES" > /dev/null 2>&1 || LEFT="$LEFT a process of the spike;"
  [ ! -e "$BUILD" ] || LEFT="$LEFT $BUILD;"
  [ -z "$LEFT" ] || say "STILL THERE:$LEFT run sh spike/run.sh --undo --spike-id $SPIKE_ID, and send that record too"
  [ "$NET_OFF" = 0 ] || say "THE NETWORK MAY STILL BE OFF: turn it on again."
}

# -- values -----------------------------------------------------------------------------------------------------------------
is_identifier() {
  case "$1" in
    *[!A-Za-z0-9.-]*|*.listener|-*) return 1 ;;
    *[A-Za-z]*) return 0 ;;
  esac
  return 1
}

spike_id() {
  if [ -n "$ID_ARG" ]; then
    is_identifier "$ID_ARG" || stop "--spike-id takes letters, digits, dots and hyphens, without .listener: $ID_ARG"
    SPIKE_ID=$ID_ARG
    return
  fi
  say ""
  say "SPIKE_ID: the identifier of this spike, in reverse-DNS form, the same in every run. Once the App ID is made,"
  say "it is its Bundle ID without .listener (developer.apple.com, Certificates, Identifiers & Profiles, Identifiers)."
  while :; do
    ask "Type SPIKE_ID and press return:"
    if is_identifier "$ANSWER"; then break; fi
    say "letters, digits, dots and hyphens, without .listener"
  done
  SPIKE_ID=$ANSWER
}

names() {
  USER_ID=$(id -u)
  SPIKE=gui/$USER_ID/$SPIKE_ID.listener
  N=$SPIKE_ID.notarized
  NSPIKE=gui/$USER_ID/$N
  L=$BUILD/xpc-spike-listen
  APP=$BUILD/xpc-spike.app
  THIEF=$BUILD/xpc-spike-thief.app
  ENT=$BUILD/xpc-spike.entitlements
  C=$BUILD/xpc-spike-send
  CS=$BUILD/xpc-spike-send-signed
  CU=$BUILD/xpc-spike-send-unnotarized
  CO=$BUILD/xpc-spike-send-offline
  CR=$BUILD/xpc-spike-send-no-runtime
  BARE=$BUILD/$SPIKE_ID.listener.plist
  BUNDLED=$BUILD/$SPIKE_ID.listener.bundle.plist
  SLOG=$BUILD/spike.log
}

online() { curl -sS -m 5 -o /dev/null "$ONLINE_URL" > /dev/null 2>&1; }

session() {
  [ -z "${SSH_CONNECTION:-}" ] || stop "this is a session over ssh: run it in Terminal on the Mac itself"
  launchctl print "gui/$(id -u)" > /dev/null 2>&1 || stop "launchd shows no GUI session of this account: log in on the Mac"
}

tools() {
  for tool in "$@"; do
    command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
  done
}

identity() {
  security find-identity -v -p codesigning > "$T/identities" 2>&1 || { quote "$T/identities"; stop "security cannot list the identities"; }
  awk '!match($0, /"Developer ID Application: [^"]*"$/) { next }
    length($2) == 40 && $2 ~ /^[0-9A-Fa-f]+$/ { print $2 " " substr($0, RSTART + 1, RLENGTH - 2) }' "$T/identities" \
    | sort -u > "$T/identity"
  count=$(grep -c . "$T/identity")
  if [ "$count" != 1 ]; then
    quote "$T/identities"
    stop "the keychain has $count identities \"Developer ID Application\" and this takes exactly one (doc/mvp-install.md, section 2)"
  fi
  IDENTITY=$(cut -d ' ' -f 1 "$T/identity")
  IDENTITY_NAME=$(cut -d ' ' -f 2- "$T/identity")
  TEAM=$(sed -n 's/.*(\([A-Z0-9]\{10\}\))$/\1/p' "$T/identity")
  [ -n "$TEAM" ] || stop "the identity's name ends in no team of ten characters: $IDENTITY_NAME"
}

nothing_left() {
  LEFT=''
  for j in "$SPIKE" "$NSPIKE"; do
    ! launchctl print "$j" > /dev/null 2>&1 || LEFT="$LEFT the job $j;"
  done
  ! pgrep -f "$PROCESSES" > /dev/null 2>&1 || LEFT="$LEFT a process of the spike;"
  # security sees the file-based keychains only; what the bundle alone reaches shows at E6.
  for s in $ITEMS; do
    if security find-generic-password -s "$s" > "$T/find" 2>&1; then
      LEFT="$LEFT the keychain item $s;"
    elif ! grep -q 'could not be found' "$T/find"; then
      quote "$T/find"
      stop "security cannot say whether there is a keychain item $s"
    fi
  done
  [ -z "$LEFT" ] || stop "left by an earlier run:$LEFT remove it with: sh spike/run.sh --undo --spike-id $SPIKE_ID"
}

ask_notary() {
  [ -z "$NOTARY" ] || return 0
  say ""
  say "The notary profile: the name under which notarytool keeps the notarization credential in the login keychain,"
  say "the one ci/package/sign-mac.sh takes as --profile. It was chosen when it was made (doc/mvp-install.md,"
  say "section 2, point 2), which names no default. For one not made yet, choose a name now."
  while [ -z "$NOTARY" ]; do
    ask "Type the profile's name and press return:"
    NOTARY=$ANSWER
  done
}

ask_profile() {
  if [ "$PROF_GIVEN" = 0 ]; then
    say ""
    say "macOS may ask now whether Terminal may access the Downloads folder."
    ls -t "$HOME"/Downloads/*.provisionprofile > "$T/profiles" 2> /dev/null
    newest=$(head -n 1 "$T/profiles")
    say "The provisioning profile: the Developer ID profile for the App ID $SPIKE_ID.listener, downloaded from"
    say "developer.apple.com (Certificates, Identifiers & Profiles, Profiles); the browser puts it into Downloads."
    if [ -n "$newest" ]; then
      say "In $HOME/Downloads, the newest first:"
      quote "$T/profiles"
      ask "Type y for $newest, or the full path of another one; an empty answer: the experiment is not run:"
      [ "$ANSWER" != y ] || ANSWER=$newest
    else
      say "$HOME/Downloads shows no file ending in .provisionprofile."
      ask "Type its full path; an empty answer: the experiment is not run:"
    fi
    PROF=$ANSWER
  fi
  [ -n "$PROF" ] || return 0
  case "$PROF" in
    "~/"*) PROF=$HOME/${PROF#??} ;;
    /*) ;;
    *) PROF=$CALLED_FROM/$PROF ;;
  esac
  case "$PROF" in *\'*|*\$*) stop "make cannot take a path with ' or \$: copy the profile to another name: $PROF" ;; esac
  { [ -f "$PROF" ] && [ -r "$PROF" ]; } || stop "the profile is not a readable file: $PROF (give its full path with --profile)"
}

# A copy installed on the Mac would let a bundle start whether or not its embedded one does.
ask_installed() {
  [ -n "$PROF" ] || return 0
  say ""
  while :; do
    ask 'Is a provisioning profile installed on this Mac (System Settings, search "Profiles")? Type yes or no and press return:'
    case "$ANSWER" in yes|no) break ;; esac
  done
  INSTALLED=$ANSWER
}

notary_usable() {
  while :; do
    say "+ xcrun notarytool history --keychain-profile$(shown "$NOTARY")"
    if xcrun notarytool history --keychain-profile "$NOTARY" < /dev/null > "$T/history" 2>&1; then
      say "the notary profile $NOTARY is usable (the history it listed is not copied here)"
      return
    fi
    quote "$T/history"
    say ""
    say "The notary profile $NOTARY is not usable. If it is not made yet: open a second Terminal window and run"
    say ""
    say "  printf 'Apple account mail address: '; read -r A; xcrun notarytool store-credentials '$NOTARY' --apple-id \"\$A\" --team-id $TEAM"
    say ""
    say "It asks first for the Apple account's mail address; then notarytool itself asks for an app-specific password"
    say "(made at account.apple.com; nothing shows while it is typed), checks it with Apple and keeps it in the login"
    say "keychain (doc/mvp-install.md, section 2). Then come back here. Ctrl-C ends this script."
    ask "Press return to check again:"
  done
}

# -- what the steps share ---------------------------------------------------------------------------------------------------
mark() { M=$(wc -l < "$SLOG" | tr -d ' '); }

# new: what the listener wrote since mark, in $T/new; the lines that are no start of a listener in $T/events.
new() {
  sleep 1
  tail -n "+$((M + 1))" "$SLOG" > "$T/new"
  say "-- new in the listener's log:"
  quote "$T/new"
  grep -v -e '^started as ' -e '^requires: ' "$T/new" > "$T/events"
}

events() { printf '%s\n' "$@" | cmp -s - "$T/events"; }
event() { grep -qxF -- "$1" "$T/events"; }
started() { grep -q '^started as ' "$T/new"; }
logged() { tr '\n' ';' < "$T/new"; }
answered() { [ "$RC" = 0 ] && [ "$FIRST" = "answered: $1" ]; }
closed() { [ "$RC" = 2 ] && [ "$FIRST" = "the listener closed the connection" ]; }
said() { printf '%s' "the sender said \"$FIRST\" (exit $RC)"; }
silent() { [ "$RC" = 0 ] && [ ! -s "$T/out" ]; }
not_found() { [ "$RC" != 0 ] && grep -qF 'The specified item could not be found in the keychain.' "$T/out"; }
no_process() { [ "$RC" = 1 ] && [ ! -s "$T/out" ]; }

# must COMMAND...: a command that has to succeed.
must() {
  run "$@"
  [ "$RC" = 0 ] || back "$1 ended with status $RC"
}

# quiet COMMAND...: a command that has to succeed and print nothing.
quiet() {
  run "$@"
  silent || back "$1 $2 ended with status $RC or printed something"
}

# bootout JOB: and the wait until launchd no longer shows it; the next bootstrap of its label fails before that.
bootout() {
  quiet launchctl bootout "$1"
  waited=0
  while launchctl print "$1" > /dev/null 2>&1; do
    [ "$waited" -lt 10 ] || back "launchd still shows $1 10 s after its bootout"
    sleep 1
    waited=$((waited + 1))
  done
}

# expect VERB ANSWER: the signed sender gets that answer.
expect() {
  run "$CS" "$1"
  answered "$2" || back "$1: $(said), not \"answered: $2\""
}

# sign FILE OPTIONS...: codesign with the identity.
sign() {
  file=$1
  shift
  say "the keychain asks for its password for codesign now: Allow, never Always Allow"
  run codesign --force "$@" --sign "$IDENTITY" "$file"
  { [ "$RC" = 0 ] && grep -q 'replacing existing signature' "$T/out"; } \
    || back "codesign of $file: status $RC, or not \"replacing existing signature\""
}

sign_listener() { sign "$L" --options runtime --timestamp --identifier "$SPIKE_ID.listener"; }
sign_sender() { sign "$CS" --options runtime --timestamp --identifier "$SPIKE_ID"; }

# signature FILE: DIRECTORY is its CodeDirectory line, CDHASH its cdhash.
signature() {
  must codesign --display --verbose=4 "$1"
  DIRECTORY=$(grep '^CodeDirectory ' "$T/out" | head -n 1)
  CDHASH=$(sed -n 's/^CDHash=//p' "$T/out" | head -n 1)
  [ "${#CDHASH}" = 40 ] || back "codesign shows no CDHash of $1"
}

network_off() {
  NET_OFF=1
  tries=0
  while :; do
    ask "turn the network off now (Wi-Fi off in Control Centre, any cable out), then press return"
    run curl -sS -m 5 -o /dev/null "$ONLINE_URL"
    [ "$RC" = 0 ] || return 0
    tries=$((tries + 1))
    [ "$tries" -lt 3 ] || back "the network still answers after the third time"
    say "the network still answers"
  done
}

network_on() {
  ask "turn the network on again (Wi-Fi on, the cable back), then press return"
  from=$(date +%s)
  until online; do
    [ $(($(date +%s) - from)) -lt 60 ] || back "the network did not come back within 60 s"
    sleep 2
  done
  quiet curl -sS -m 5 -o /dev/null "$ONLINE_URL"
  NET_OFF=0
}

# -- the spike --------------------------------------------------------------------------------------------------------------
spike_steps() {
  begin make-spike "builds the spike"
  must make clean
  must make spike TEAM_ID="$TEAM" SPIKE_ID="$SPIKE_ID"
  grep -q '^wrote ' "$T/out" || back "make spike names nothing it wrote"
  must cp "$C" "$CS"
  touch "$SLOG"
  ok

  begin 1 "the listener and the signed sender are signed"
  sign_listener
  sign_sender
  ok

  begin 2 "launchd takes the listener's job"
  quiet launchctl bootstrap "gui/$USER_ID" "$BARE"
  must launchctl print "$SPIKE"
  grep -qF 'state = not running' "$T/out" || back "the job is not \"state = not running\""
  grep -qF "program = $L" "$T/out" || back "the job's program is not $L"
  ok

  begin 3 "the signed sender passes"
  mark
  run "$CS" hello
  new
  { answered hello && events passed; } || back "$(said); the log: $(logged)"
  ok

  begin 4 "the unsigned sender is refused"
  mark
  run "$C" hello
  new
  { closed && events "refused: requirement"; } || back "$(said); the log: $(logged)"
  ok

  begin 5 "a message sent before an exec is judged by the process that sent it"
  mark
  run launchctl kickstart "$SPIKE"
  sleep 1
  must launchctl kill SIGSTOP "$SPIKE"
  say "+$(shown "$C" --exec-after-send "$CS" hello) &"
  rm -f "$T/bg.rc"
  { "$C" --exec-after-send "$CS" hello > "$T/bg" 2>&1 < /dev/null; echo "$?" > "$T/bg.rc"; } &
  job=$!
  sleep 3
  must launchctl kill SIGCONT "$SPIKE"
  waited=0
  until [ -s "$T/bg.rc" ]; do
    if [ "$waited" -ge 30 ]; then
      pkill -f "$PROCESSES"
      kill "$job" 2> /dev/null
      quote "$T/bg"
      back "Stop: the sender in the background did not end within 30 s"
    fi
    sleep 1
    waited=$((waited + 1))
  done
  wait "$job"
  quote "$T/bg"
  bg=$(cat "$T/bg.rc")
  say "(exit $bg)"
  new
  ! event passed || back "Stop: the log says passed: XPC does not judge the message by the process that sent it"
  { [ "$bg" = 0 ] && grep -qxF 'sent as the unsigned tool; becoming the signed one by exec' "$T/bg" \
    && grep -qxF 'waiting 10 s, sending nothing' "$T/bg"; } || back "the sender in the background did not do its two parts (exit $bg)"
  if events "refused: requirement"; then
    ok
  elif events "ended before a message"; then
    UNSHOWN="Step 5 shows nothing either way (the request did not survive the exec): the designer says what to try next."
    see "ended before a message: the request did not survive the exec, which shows nothing either way"
  else
    back "the log: $(logged)"
  fi

  begin 6 "a sender with get-task-allow is refused"
  sign "$CS" --options runtime --timestamp --identifier "$SPIKE_ID" --entitlements "$BUILD/get-task-allow.plist"
  mark
  run "$CS" hello
  new
  if closed && events "refused: requirement"; then got=refused
  elif answered hello && events passed; then got=answered
  else got="$(said); the log: $(logged)"
  fi
  sign_sender
  case "$got" in
    refused) ok ;;
    answered) see "answered: hello: the entitlement term is not taken, and the requirement loses it" ;;
    *) back "$got" ;;
  esac

  begin 7 "a sender without the hardened runtime, with a requirement that has no term for it"
  sign "$CS" --timestamp --identifier "$SPIKE_ID"
  mark
  run "$CS" hello
  new
  if answered hello && events passed; then got="answered: hello, as the designer expects"
  elif closed && events "refused: requirement"; then got="refused: requirement"
  else got=''
  fi
  why="$(said); the log: $(logged)"
  sign_sender
  [ -n "$got" ] || back "$why"
  see "$got"

  begin 8 "the sender refuses a listener under another identifier"
  sign "$L" --options runtime --timestamp --identifier "$SPIKE_ID.other"
  mark
  run launchctl kill SIGTERM "$SPIKE"
  sleep 1
  run "$CS" hello
  new
  got=''
  if [ "$RC" = 2 ] && [ "$FIRST" = "the listener does not satisfy its requirement" ] && started && events passed; then
    got=refused
  fi
  why="$(said); the log: $(logged)"
  sign_listener
  run launchctl kill SIGTERM "$SPIKE"
  sleep 1
  [ -n "$got" ] || back "$why"
  ok

  begin 9 "a launch agent can ask for user presence"
  say "touch the sensor or type the login password now; the prompt closes after 45 s"
  mark
  run "$CS" prompt
  new
  { answered "done" && events passed "answered: done"; } || back "Stop: $(said); the log: $(logged)"
  ok

  begin 10 "a launch agent uses an item of the login keychain whose access list names it"
  mark
  run "$CS" keychain
  new
  { answered "read back, deleted" && events passed "answered: read back, deleted"; } || back "Stop: $(said); the log: $(logged)"
  ok

  notarized_steps

  begin 11 "without the job the service is not there"
  bootout "$SPIKE"
  run "$CS" hello
  { [ "$RC" = 2 ] && [ "$FIRST" = "the service is not there" ]; } || back "$(said)"
  ok

  begin 12 "nothing of the spike is left"
  sleep 1
  run pgrep -fl "$PROCESSES"
  no_process || back "a process of the spike is left"
  run security find-generic-password -s xpc-spike
  not_found || back "the keychain item xpc-spike is not gone"
  ok

  begin 13 "the build is removed"
  must make clean
  [ ! -e "$BUILD" ] || back "$BUILD is still there"
  ok
}

# -- the notarized step -------------------------------------------------------------------------------------------------------
# ticket NAME CDHASH: the notary's log names the file NAME with that cdhash.
ticket() {
  tr -d '\n' < "$BUILD/notary-log.json" | tr '{}' '\n\n' | sed 's|\\/|/|g' \
    | awk -v name="/$1\"" -v hash="\"$2\"" \
      'index($0, name) && $0 ~ ("\"cdhash\"[ \t]*:[ \t]*" hash) { found = 1 } END { exit !found }'
}

notarized_steps() {
  begin N1 "three builds of the sender, each with a cdhash of its own"
  sign "$CU" --options runtime --timestamp --identifier "$SPIKE_ID"
  sign "$CO" --options runtime --timestamp --identifier "$SPIKE_ID"
  hashes=''
  for f in "$CS" "$CU" "$CO"; do
    signature "$f"
    case "$DIRECTORY" in *'flags=0x10000(runtime)'*) ;; *) back "$f is not signed with the hardened runtime: $DIRECTORY" ;; esac
    case " $hashes " in *" $CDHASH "*) back "two of the three senders have the cdhash $CDHASH" ;; esac
    hashes="$hashes $CDHASH"
    [ "$f" != "$CS" ] || HASH_SIGNED=$CDHASH
    [ "$f" != "$CO" ] || HASH_OFFLINE=$CDHASH
  done
  ok

  begin N2 "the job that requires notarized refuses a sender never notarized"
  quiet launchctl bootstrap "gui/$USER_ID" "$BUILD/$N.plist"
  mark
  run "$CU" --notarized hello
  got="$(said)"
  refused=0
  ! closed || refused=1
  run "$CU" build
  build="$RC $FIRST"
  new
  if grep -q '^the requirement is not taken' "$T/new"; then
    q1a "the listener says the requirement is not taken"
  elif event passed; then
    q1a "the sender never notarized passed"
  elif [ "$refused" = 1 ] && [ "$build" = "0 the unnotarized build" ] && grep -qxF "started as $N" "$T/new" \
    && grep -q '^requires: .* and notarized' "$T/new" && events "refused: requirement"; then
    ok
  else
    back "$got; build: $build; the log: $(logged)"
  fi

  OFFLINE_FIRST=''
  if [ "$Q1" != a ]; then notary_submit; offline_first; both_pass; fi
  if [ "$Q1" != a ]; then without_runtime; fi
  if [ "$Q1" != a ]; then kept_offline; fi
  for s in N3 N4 N5 N6 N7; do
    case "$RAN" in *" $s "*) ;; *) skip "$s" "Q1: a" ;; esac
  done

  begin N8 "the notarized job is gone"
  bootout "$NSPIKE"
  ok
}

notary_submit() {
  begin N3 "the notary service accepts the two senders that are to pass"
  must mkdir "$BUILD/notarize"
  must cp "$CS" "$CO" "$BUILD/notarize/"
  must ditto -c -k --keepParent "$BUILD/notarize" "$BUILD/notarize.zip"
  say "the submission takes minutes"
  from=$(date +%s)
  run xcrun notarytool submit "$BUILD/notarize.zip" --keychain-profile "$NOTARY" --wait
  took=$(($(date +%s) - from))
  submit=$RC
  submission=$(sed -n 's/^ *id: *\([0-9A-Fa-f][0-9A-Fa-f-]*\) *$/\1/p' "$T/out" | head -n 1)
  status=$(sed -n 's/^ *status: *//p' "$T/out" | tail -n 1 | sed 's/ *$//')
  [ -n "$submission" ] || back "notarytool printed no id (status $submit)"
  run xcrun notarytool log "$submission" --keychain-profile "$NOTARY" "$BUILD/notary-log.json"
  fetched=$RC
  if [ -f "$BUILD/notary-log.json" ]; then
    say "-- notary-log.json:"
    quote "$BUILD/notary-log.json"
  fi
  { [ "$submit" = 0 ] && [ "$status" = Accepted ]; } || back "status \"$status\" (notarytool ended with $submit); the log's issues are above"
  [ "$fetched" = 0 ] || back "notarytool did not give the log"
  ticket "${CS##*/}" "$HASH_SIGNED" || back "ticketContents does not name ${CS##*/} with the cdhash $HASH_SIGNED"
  ticket "${CO##*/}" "$HASH_OFFLINE" || back "ticketContents does not name ${CO##*/} with the cdhash $HASH_OFFLINE"
  see "Accepted after $took s, Q1's cost per test build; both files with their cdhashes"
}

offline_first() {
  begin N4 "a sender notarized and never checked, with the network off"
  network_off
  mark
  from=$(date +%s)
  run "$CO" --notarized hello
  took=$(($(date +%s) - from))
  new
  if answered hello && events passed; then
    OFFLINE_FIRST="answered: hello and passed: the Mac takes a ticket it never checked without the network ($took s)"
  elif closed && events "refused: requirement"; then
    OFFLINE_FIRST="the listener closed the connection and refused: requirement ($took s)"
  elif [ "$FIRST" = "no answer within 15 s" ]; then
    OFFLINE_FIRST="no answer within 15 s: a new pledge needs the network for its first connection ($took s)"
  else
    back "$(said); the log: $(logged)"
  fi
  see "$OFFLINE_FIRST"
}

both_pass() {
  begin N5 "both notarized senders pass with the network on"
  network_on
  mark
  run /usr/bin/time -p "$CS" --notarized hello
  one=refused two=refused
  ! answered hello || one=passed
  closed || [ "$one" = passed ] || one="$(said)"
  took_one=$(sed -n 's/^real *//p' "$T/out")
  run /usr/bin/time -p "$CO" --notarized hello
  ! answered hello || two=passed
  closed || [ "$two" = passed ] || two="$(said)"
  took_two=$(sed -n 's/^real *//p' "$T/out")
  new
  run codesign --verify --verbose=2 -R==notarized "$CS"
  outside="exit $RC: $(tr '\n' ';' < "$T/out")"
  if [ "$one $two" = "passed passed" ] && events passed passed; then
    see "both answered: hello and passed ($took_one s, $took_two s); codesign -R=notarized: $outside"
  elif [ "$one $two" = "refused refused" ] && events "refused: requirement" "refused: requirement"; then
    q1a "both notarized senders are refused; codesign -R=notarized: $outside"
  else
    back "the first: $one; the second: $two; the log: $(logged); N4 was: $OFFLINE_FIRST"
  fi
}

without_runtime() {
  begin N6 "the notarized sender signed again without the hardened runtime is refused"
  must cp "$CS" "$CR"
  sign "$CR" --timestamp --identifier "$SPIKE_ID"
  signature "$CR"
  case "$DIRECTORY" in *'flags=0x0(none)'*) ;; *) back "its flags are not 0x0(none): $DIRECTORY" ;; esac
  [ "$CDHASH" != "$HASH_SIGNED" ] || back "its cdhash is the signed sender's"
  mark
  run "$CR" --notarized hello
  new
  if event passed; then
    q1a "the sender without the hardened runtime passed"
  elif closed && events "refused: requirement"; then
    ok
  else
    back "$(said); the log: $(logged)"
  fi
}

kept_offline() {
  begin N7 "a notarized sender checked before passes with the network off"
  network_off
  mark
  run "$CS" --notarized hello
  new
  if answered hello && events passed; then got=passed
  elif closed || event "refused: requirement" || [ "$FIRST" = "no answer within 15 s" ]; then got=refused
  else got=other
  fi
  why="$(said); the log: $(logged)"
  network_on
  case "$got" in
    passed) Q1=c; ok ;;
    refused) q1a "every check needs the network: $why" ;;
    *) back "$why" ;;
  esac
}

# -- the experiment -------------------------------------------------------------------------------------------------------------
# strings KEY: the strings under that key in the XML plutil printed into $T/out.
strings() {
  awk -v key="<key>$1</key>" 'index($0, key) { on = 1; next } on && /<key>/ { exit }
    on && match($0, /<string>[^<]*<\/string>/) { print substr($0, RSTART + 8, RLENGTH - 17) }' "$T/out" | tr '\n' ' ' | sed 's/ $//'
}

sign_bundle() {
  sign "$APP" --options runtime --timestamp --entitlements "$ENT"
  must codesign --verify --strict --verbose=2 "$APP"
  { grep -q 'valid on disk' "$T/out" && grep -q 'satisfies its Designated Requirement' "$T/out"; } \
    || back "codesign --verify does not say: valid on disk, satisfies its Designated Requirement"
  must codesign --display --entitlements - "$APP"
  for want in com.apple.application-identifier com.apple.developer.team-identifier "$TEAM.$SPIKE_ID.listener"; do
    grep -qF -- "$want" "$T/out" || back "the bundle's entitlements do not show $want"
  done
  grep -q -E "$TEAM([^A-Z0-9.]|\$)" "$T/out" || back "the bundle's entitlements do not show the team $TEAM"
  if [ "$ENT" = "$BUILD/xpc-spike.entitlements" ]; then
    grep -qF keychain-access-groups "$T/out" || back "the bundle's entitlements do not show keychain-access-groups"
  else
    ! grep -qF keychain-access-groups "$T/out" || back "the bundle's entitlements still show keychain-access-groups"
  fi
}

# bundled_job: loads the bundled listener and sends to it. WAY is started, not-started or what differed.
bundled_job() {
  quiet launchctl bootstrap "gui/$USER_ID" "$BUNDLED"
  must launchctl print "$SPIKE"
  grep -qF "program = $APP/Contents/MacOS/xpc-spike-listen" "$T/out" || back "the job's program is not the bundle's"
  grep -qF 'state = not running' "$T/out" || back "the job is not \"state = not running\""
  mark
  run "$CS" hello
  signed="$(said)"
  signed_ok=0 signed_lost=0
  ! answered hello || signed_ok=1
  if closed || [ "$FIRST" = "no answer within 15 s" ]; then signed_lost=1; fi
  run "$C" hello
  unsigned_ok=0
  ! closed || unsigned_ok=1
  unsigned="$(said)"
  new
  if [ "$signed_ok$unsigned_ok" = 11 ] && started && events passed "refused: requirement"; then
    WAY=started
  elif [ "$signed_lost" = 1 ] && ! started; then
    WAY=not-started
  else
    WAY="signed: $signed; unsigned: $unsigned; the log: $(logged)"
  fi
}

# direct PROGRAM: runs its direct. SIX: its six lines came; REACHED: one of them reached the item; CODES: their statuses.
direct() {
  run "$1" direct
  SIX=0 REACHED=0
  ! grep -q -E ': (done$|read: )' "$T/out" || REACHED=1
  lines=$(sed -n -E 's/^(read without the group|read with the group|update with the group|delete without the group|delete with the group|add with the group): (status -?[0-9]+ .*|done|read: .*)$/\1/p' "$T/out" | tr '\n' ',')
  if [ "$RC" = 0 ] && [ "$(grep -c . "$T/out")" = 6 ] \
    && [ "$lines" = "read without the group,read with the group,update with the group,delete without the group,delete with the group,add with the group," ]; then
    SIX=1
  fi
  CODES=$(sed -n 's/^[a-z ]*: status \(-*[0-9]*\) .*/\1/p' "$T/out" | tr '\n' ' ' | sed 's/ $//')
}

experiment_steps() {
  EXPERIMENT='not finished'
  begin make-experiment "builds the spike and the experiment's bundles"
  must make clean
  must make spike TEAM_ID="$TEAM" SPIKE_ID="$SPIKE_ID"
  grep -q '^wrote ' "$T/out" || back "make spike names nothing it wrote"
  must make spike-bundle TEAM_ID="$TEAM" SPIKE_ID="$SPIKE_ID" PROFILE="$PROF"
  grep -q '^wrote ' "$T/out" || back "make spike-bundle names nothing it wrote"
  must cp "$C" "$CS"
  touch "$SLOG"
  ok

  begin E1 "what the profile authorizes, and until when"
  quiet security cms -D -i "$PROF" -o "$BUILD/profile.plist"
  say "-- profile.plist (in the record only):"
  sed 's/^/  | /' "$BUILD/profile.plist" >> "$LOG"
  must plutil -extract Entitlements xml1 -o - "$BUILD/profile.plist"
  appid=$(strings com.apple.application-identifier)
  team=$(strings com.apple.developer.team-identifier)
  groups=$(strings keychain-access-groups)
  must plutil -extract ProvisionsAllDevices raw -o - "$BUILD/profile.plist"
  all=$FIRST
  must plutil -extract ExpirationDate raw -o - "$BUILD/profile.plist"
  expires=$FIRST
  [ "$appid" = "$TEAM.$SPIKE_ID.listener" ] || back "the application identifier is \"$appid\", not $TEAM.$SPIKE_ID.listener"
  [ "$team" = "$TEAM" ] || back "the team identifier is \"$team\", not $TEAM"
  [ "$all" = true ] || back "ProvisionsAllDevices is \"$all\", not true"
  [ -n "$expires" ] || back "the profile shows no expiry"
  see "keychain-access-groups: ${groups:-not listed}; the profile expires $expires"

  begin E2 "the listener and the signed sender are signed"
  sign_listener
  sign_sender
  ok

  begin E3 "the bundle is signed with the three entitlements"
  sign_bundle
  ok

  begin E4 "the bare program has no access group in the data protection keychain"
  quiet launchctl bootstrap "gui/$USER_ID" "$BARE"
  mark
  run "$CS" old-add
  old="$(said)" old_ok=0
  ! answered "old item added" || old_ok=1
  run "$CS" dp-add
  add="$(said)" add_line=$FIRST
  new
  bootout "$SPIKE"
  [ "$add_line" != "answered: added" ] || back "dp-add answers added: the data protection keychain does not need the bundle"
  [ "$old_ok" = 1 ] || back "old-add: $old"
  case "$add_line" in "answered: failed at add: status -34018 "*) ;; *) back "dp-add: $add" ;; esac
  { started && [ "$(grep -cx passed "$T/events")" = 2 ] && event "answered: old item added" && event "$add_line" \
    && [ "$(grep -c . "$T/events")" = 4 ]; } || back "the log: $(logged)"
  run security find-generic-password -s xpc-spike-move
  { [ "$RC" = 0 ] && grep -qF '"svce"<blob>="xpc-spike-move"' "$T/out"; } || back "security does not show the item xpc-spike-move"
  ok

  begin E5 "launchd starts the bundled listener, and it takes the signed sender only"
  bundled_job
  if [ "$WAY" = started ]; then
    see "started the first way, with xpc-spike.entitlements (three entitlements)"
  elif [ "$WAY" = not-started ]; then
    say "the system did not start the bundle: the second way, without keychain-access-groups"
    run launchctl print "$SPIKE"
    grep -i 'last exit' "$T/out" > "$T/exit"
    say "-- the lines that name the last exit:"
    quote "$T/exit"
    run /usr/bin/log show --last 2m --style compact --predicate 'process == "amfid" OR sender == "AppleMobileFileIntegrity"'
    bootout "$SPIKE"
    ENT=$BUILD/xpc-spike-appid.entitlements
    sign_bundle
    bundled_job
    [ "$WAY" = started ] || back "neither way starts the bundle: $WAY"
    see "started the second way, with xpc-spike-appid.entitlements (two entitlements); the first way did not start"
  else
    back "$WAY"
  fi

  begin E6 "the bundled listener adds, reads and changes its own item"
  mark
  expect dp-add "added"
  expect dp-read "read: first"
  expect dp-update "updated"
  expect dp-read "read: second"
  new
  events passed "answered: added" passed "answered: read: first" passed "answered: updated" passed "answered: read: second" \
    || back "the log: $(logged)"
  ok

  begin E7 "another program can do nothing with that item"
  expected="-25300 -34018 -34018 -34018 -34018 -34018"
  others=''
  for p in "$C" "$CS"; do
    direct "$p"
    [ "$REACHED" = 0 ] || back "Stop: another program reached the item"
    { [ "$SIX" = 1 ] && [ "$(echo "$CODES" | wc -w | tr -d ' ')" = 6 ]; } || back "${p##*/} direct: not six lines with a status each"
    case " $CODES " in *" 0 "*) back "${p##*/} direct: a status is 0" ;; esac
    [ "$CODES" = "$expected" ] || others="$others ${p##*/}: $CODES;"
  done
  run security find-generic-password -s xpc-spike-dp
  not_found || back "security finds the item xpc-spike-dp"
  run security delete-generic-password -s xpc-spike-dp
  not_found || back "security delete-generic-password does not say that there is no item"
  run "$CS" dp-read
  answered "read: second" || back "Stop: the item is not untouched: $(said)"
  if [ -z "$others" ]; then ok; else see "all refused, with other statuses than expected:$others"; fi

  begin E8 "a copy of the bundle signed ad hoc, claiming the group, can do nothing with it"
  run codesign --force --sign - --entitlements "$ENT" "$THIEF"
  { [ "$RC" = 0 ] && ! grep -v -q 'replacing existing signature' "$T/out"; } || back "codesign --sign - ended with $RC or said something else"
  direct "$THIEF/Contents/MacOS/xpc-spike-send"
  [ "$REACHED" = 0 ] || back "Stop: the copy signed ad hoc reached the item"
  if [ "$RC" = 137 ]; then
    say "killed: the system does not start it"
  else
    [ "$SIX" = 1 ] || back "neither killed (status $RC) nor six refusing lines"
    case " $CODES " in *" 0 "*) back "a status is 0" ;; esac
  fi
  run "$CS" dp-read
  answered "read: second" || back "Stop: the item is not untouched: $(said)"
  ok

  begin E9 "a program the identity signs under another identifier with the holder's profile"
  sign "$THIEF" --options runtime --timestamp --entitlements "$ENT"
  direct "$THIEF/Contents/MacOS/xpc-spike-send"
  if [ "$RC" = 137 ]; then got="killed"
  elif [ "$SIX" = 1 ] && [ "$REACHED" = 0 ]; then got="six refusing lines ($CODES)"
  elif [ "$SIX" = 1 ]; then got="it reaches the item: $(tr '\n' ';' < "$T/out")"
  else back "neither killed (status $RC) nor six lines"
  fi
  run "$CS" dp-read
  case "$FIRST" in "answered: "*) ;; *) back "$(said)" ;; esac
  see "$got; then dp-read: $FIRST"

  begin E10 "the item of the login keychain is moved into the group, unasked"
  mark
  run "$CS" dp-delete
  deleted=$FIRST
  case "$deleted" in "answered: deleted"|"answered: failed at delete: status -25300 "*) ;; *) back "dp-delete: $(said)" ;; esac
  run "$CS" dp-read
  case "$FIRST" in "answered: failed at read: status -25300 "*) ;; *) back "dp-read: $(said)" ;; esac
  run "$CS" move
  moved=$FIRST
  if answered "moved: the old item read unasked, the new one read back, the old one deleted"; then
    old=gone
  else
    case "$RC $moved" in "0 answered: failed at deleting the old item: status -25244 "*) old=kept ;; *) back "move: $(said)" ;; esac
  fi
  new
  run security delete-generic-password -s xpc-spike-move -a probe
  if [ "$old" = gone ]; then
    not_found || back "the move says the old item is deleted, and security delete-generic-password does not say that there is no item"
  else
    [ "$RC" = 0 ] || back "security delete-generic-password did not delete the old item: status $RC"
    say "the old item deleted with security"
  fi
  run security find-generic-password -s xpc-spike-move
  not_found || back "the old item is still in the login keychain"
  expect moved-check "the moved item reads back; the old one is gone; the moved one deleted"
  note=''
  [ "$deleted" = "answered: deleted" ] || note="; $deleted (the program of E9 deleted it)"
  see "move: $moved$note"

  begin E11 "a Secure Enclave key whose handle lies in the group signs after the prompt"
  say "touch the sensor or type the login password now; the prompt closes after 45 s"
  expect enclave "made, kept, read back, signed after the presence check, verified, deleted"
  ok

  begin E12 "a new signature of the bundle reads what the earlier one made"
  expect dp-add "added"
  sign "$APP" --options runtime --timestamp --entitlements "$ENT"
  run launchctl kill SIGTERM "$SPIKE"
  sleep 1
  expect dp-read "read: first"
  expect dp-delete "deleted"
  ok

  begin E13 "nothing of the experiment is left"
  expect cleanup "cleaned: 0 items deleted"
  bootout "$SPIKE"
  sleep 1
  run pgrep -fl "$PROCESSES"
  no_process || back "a process of the spike is left"
  run security find-generic-password -s xpc-spike-move
  not_found || back "the keychain item xpc-spike-move is not gone"
  must make clean
  [ ! -e "$BUILD" ] || back "$BUILD is still there"
  ok
}

# -- the run ----------------------------------------------------------------------------------------------------------------------
trap interrupted HUP INT TERM
trap ended EXIT

say "pledge on a Mac: the spike of the key holder over XPC, its notarized step and the experiment ($MODE)"
say "date: $(date -u '+%Y-%m-%d %H:%M:%S UTC')"
tools git
HEAD_NOW=$(git rev-parse HEAD 2> /dev/null) || stop "$MAC is in no git checkout"
say "commit of the run (HEAD): $HEAD_NOW"
if [ "$MODE" != undo ]; then
  NAMED=$(git rev-parse --verify -q "$COMMIT^{commit}") || stop "this checkout has no commit $COMMIT: fetch it"
  say "commit named (--commit): $NAMED"
fi
sw_vers > "$T/sw_vers" 2>&1
quote "$T/sw_vers"
say "uname -m: $(uname -m)"
if [ "$MODE" != undo ]; then
  git merge-base --is-ancestor "$NAMED" "$HEAD_NOW" > "$T/ancestor" 2>&1
  case $? in
    0) ;;
    1) stop "HEAD $HEAD_NOW does not descend from $NAMED, the commit named: check out $NAMED or a descendant of it, then start again" ;;
    *) quote "$T/ancestor"; stop "git merge-base failed" ;;
  esac
  # Unquoted: one path per word.
  git diff-tree -r --name-only "$NAMED" "$HEAD_NOW" -- $DEPENDS > "$T/changed" 2>&1 \
    || { quote "$T/changed"; stop "git diff-tree failed"; }
  if [ -s "$T/changed" ]; then
    quote "$T/changed"
    stop "paths the run depends on differ between $NAMED, the commit named, and HEAD $HEAD_NOW (above): check out $NAMED, then start again"
  fi
  git status --porcelain > "$T/status" 2>&1 || { quote "$T/status"; stop "git status failed"; }
  if [ -s "$T/status" ]; then
    quote "$T/status"
    stop "the checkout is not clean (above): commit, move or remove those files, then start again"
  fi
fi

session
tools make launchctl security pgrep pkill sw_vers tee awk sed
( : < "$TTY" ) 2> /dev/null || stop "there is no terminal to ask on: run it in Terminal"
exec 3< "$TTY"

if [ "$MODE" = undo ]; then
  spike_id
  names
  say "SPIKE_ID: $SPIKE_ID"
  trap '' HUP INT TERM
  undo
  [ -z "$LEFT" ] || leave 1
  leave 0
fi

tools xcrun swiftc codesign plutil ditto curl shasum
xcrun --find swiftc > /dev/null 2>&1 || stop "xcrun finds no swiftc: install Xcode or its Command Line Tools"
[ "$MODE" = experiment ] || xcrun --find notarytool > /dev/null 2>&1 \
  || stop "xcrun finds no notarytool: install Xcode or its Command Line Tools"
online || stop "$ONLINE_URL does not answer: the network has to be up"
identity
spike_id
names
if [ "$MODE" = full ]; then ask_notary; fi
ask_profile
[ "$MODE" = full ] || [ -n "$PROF" ] || stop "--experiment-only needs the provisioning profile"
ask_installed
nothing_left
if [ "$MODE" = full ]; then notary_usable; fi

say ""
say "team: $TEAM"
say "SPIKE_ID: $SPIKE_ID"
say "identity: $IDENTITY $IDENTITY_NAME"
[ "$MODE" != full ] || say "notary profile: $NOTARY"
if [ -n "$PROF" ]; then
  say "provisioning profile: $PROF (sha256 $(shasum -a 256 < "$PROF" | cut -d ' ' -f 1))"
  say "installed provisioning profile: $INSTALLED (the operator's answer)"
  [ "$INSTALLED" != yes ] \
    || say "a pass of E5, E6, E9 and E10's read then does not show that the embedded profile alone does it; remove the installed copy and run --experiment-only again"
else
  say "provisioning profile: none, so the experiment is not run"
fi

SPIKE_PLAN="make-spike 1 2 3 4 5 6 7 8 9 10 N1 N2 N3 N4 N5 N6 N7 N8 11 12 13"
EXPERIMENT_PLAN="make-experiment E1 E2 E3 E4 E5 E6 E7 E8 E9 E10 E11 E12 E13"
[ "$MODE" != experiment ] || SPIKE_PLAN=''
[ -n "$PROF" ] || EXPERIMENT_PLAN=''
PLAN="$SPIKE_PLAN $EXPERIMENT_PLAN"
STARTED=1
[ "$MODE" != full ] || spike_steps
if [ -n "$PROF" ]; then
  experiment_steps
  EXPERIMENT='go on'
fi
STARTED=0
summary
leave 0
