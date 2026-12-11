#!/bin/sh
# The operator's hand test of a person's setup on a Mac as one run: the site bundle and its one-time code, `pledge setup`
# against the key holder of the installed package, the four keys in the holder, the VPN key in pledge's file, `pledge
# status` and `pledge keys list`, and then what retires all of it, with one record. ../../doc/setup-on-a-mac.md says what
# each step runs and shows. The commands and the expected words are listed below, and --check-pages holds each to the row
# of its step. It runs against the state directory and the socket directory of its own, never the person's, and against
# any site's broker. The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), with the package of
# a release installed, from the root of the checkout that is on that release's commit:
#   sh crates/p-ledge/mac/hand-test/setup-run.sh
#   sh crates/p-ledge/mac/hand-test/setup-run.sh --undo
#   sh crates/p-ledge/mac/hand-test/setup-run.sh --check-pages     (on any machine; runs nothing of the test)
# It takes no value: the release is the tag release-* on the checkout's commit, the bundle the file *.pledge in Downloads,
# and whom it is for, the site, the broker, the VPN and the backup are what the bundle says. Where there are several of
# one, one question asks for its number. --tag and --bundle name them for a test and for a script that calls this one.
# The one-time code is typed by the operator at the terminal when pledge asks for it: it is no argument. Nothing is sent to
# the site: the enrolment file this makes is deleted with the run.
#
# The question of the setup is asked in pledge's window (step 10). The script says first what to look at, asks one thing at
# a time while the window is up, and only then says what to press (../../../../ci/hand-test/README.md). pledge itself
# closes that window after 60 seconds.
# Exit code: 0 every step as expected or to see, or the undo or the check is done; 1 a step differed, the run stopped,
# something is left, or the page and this script differ; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
MAC=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$MAC/../../.." && pwd -P) || exit 2
PAGE=$MAC/../doc/setup-on-a-mac.md
. "$HERE/found.sh" || exit 2
. "$HERE/setup-parts.sh" || exit 2

HOLDER_ID=de.c-it-work.procession.pledge.holder
LIB=/usr/local/libexec/pledge
PLAN="1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24"
BLOCK_HEADING='## The values and the state directory'

# What a step runs and what it expects: the step, a dot and a name. Each stands in backquotes in the row of that step on the
# page. $PERSON, $SITE and $R in what a step expects are put in by the script.
words() {
  cat <<'WORDS'
1.run $PLEDGE --version
1.says (release
1.from built from
2.run codesign --verify --strict --verbose=2 $PLEDGE
2.valid valid on disk
2.satisfies satisfies its Designated Requirement
3.run codesign --display --verbose=4 $PLEDGE
3.identifier Identifier=de.c-it-work.procession.pledge
3.flags flags=0x10000(runtime)
3.team TeamIdentifier=
4.run launchctl print gui/$(id -u)/$HOLDER_ID.asking
4.program program =
4.missing Could not find service
5.run launchctl print gui/$(id -u)/$HOLDER_ID.automatic
6.run cp $BUNDLE $R/bundle.pledge; chmod 600 $R/bundle.pledge
7.run $PLEDGE serve --state-dir $R/state --socket-dir $R/run
7.directories pledge: use these directories with every command:
7.notice pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.
7.serving pledge: serving. SSH agent socket:
8.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
8.person person: not set
8.broker broker: not configured
9.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
10.run env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/bundle.pledge --state-dir $R/state --socket-dir $R/run
10.code One-time code (it is not shown):
10.terminal Allow? [y/N]
10.title set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection
10.vpn , and the VPN key
10.backup , and preserve's backup key
10.labels site, person, broker, TLS root, approvals CA, SSH CA
10.client , VPN client CA
10.lines , preserve's backup key logs in as, backup host key
10.button Go on to the touch
10.decline Decline
10.done pledge is set up for $PERSON at the site $SITE.
10.send Send this file to the administrator: $R/$PERSON-$SITE.enrolment
10.agent IdentityAgent "
10.mcp To register pact with Claude Code, run:
10.pinned The site has pinned the release
11.run ls -l $R/$PERSON-$SITE.enrolment
11.mode -rw-------
12.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
12.person person: $PERSON
12.site site: $SITE
12.keys confirmed automatic delegation connection
12.fingerprint SHA256:
12.vpn vpn:
12.nocert no certificate taken yet
12.broker broker:
13.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
13.usable usable
13.presence presence, usable
13.none none, usable
13.vpn vpn     no certificate
14.run pgrep -fl pledge-key-holder
14.asking pledge-key-holder asking
14.automatic pledge-key-holder automatic
15.run find $R/state -type f
15.own own-keys.json
15.key vpn/key.pk8
16.run grep -rl 'PRIVATE KEY' $R/state
17.run ls -ld $R/state/vpn $R/state/vpn/key.pk8
17.dir drwx------
17.file -rw-------
18.run $PLEDGE history --verify --state-dir $R/state --socket-dir $R/run
18.created key-created
18.setup setup
18.vpnkey vpn-key-created
18.verified the record verified
19.run $PLEDGE keys retire $FINGERPRINT --state-dir $R/state --socket-dir $R/run
19.question retire the key
20.run $PLEDGE keys retire vpn --state-dir $R/state --socket-dir $R/run
20.question retire the VPN key for the site $SITE (it is deleted)
20.deleted the VPN key is deleted
20.settings in System Settings
21.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
22.run ls -A $R/state/vpn
22.none No such file or directory
23.run sleep 2; pgrep -fl pledge-key-holder
24.run rm -r $R
WORDS
}

# w NAME: the words of NAME. A name this script uses and does not list is its fault.
w() {
  words | awk -v id="$1" '$1 == id { sub(/^[^ ]+ /, ""); print; found = 1 } END { exit !found }' && return
  echo "setup-run.sh: no words are listed as $1" >&2
  kill -TERM $$
}
# wv NAME: the same, with this run's person, site and directory put in.
wv() { w "$1" | sed -e "s|[\$]PERSON|${PERSON:-}|g" -e "s|[\$]SITE|${SITE:-}|g" -e "s|[\$]R|${R:-}|g"; }

# rows: the rows of the steps, on the page.
rows() { sed -n '/^## The steps$/,/^## What it leaves$/p' "$PAGE" | grep -E '^\| [0-9]+ \|'; }

# block FILE HEADING: the lines of the first sh block under that heading.
block() {
  HEADING=$2 awk '$0 == ENVIRON["HEADING"] { under = 1; next }
    under && /^```sh$/ { inside = 1; next }
    inside && /^```$/ { exit }
    inside' "$1"
}

# -- the check of the page --------------------------------------------------------------------------------------------------
check_page() {
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/setup-check.XXXXXX") || exit 2
  : > "$tmp/bad"
  on_page=$(rows | sed -E 's/^\| ([0-9]+) \|.*/\1/' | tr '\n' ' ')
  [ "$on_page" = "$PLAN " ] || printf '%s\n' "the steps of $PAGE are: $on_page" "the script runs: $PLAN" >> "$tmp/bad"
  for step in $PLAN; do
    grep -q "^s_$step()" "$HERE/setup-run.sh" || echo "the script has no step s_$step" >> "$tmp/bad"
  done
  words | awk '{ name = $1; sub(/^[^ ]+ /, ""); print name "\t" $0 }' > "$tmp/words"
  cut -f 1 "$tmp/words" | sort | uniq -d | sed 's/^/listed twice: /' >> "$tmp/bad"
  tab=$(printf '\t')
  while IFS=$tab read -r name text; do
    step=${name%%.*}
    rows | grep -E "^\| $step \|" | grep -qF -e "\`$text\`" \
      || echo "$name: the row of step $step has no \`$text\`" >> "$tmp/bad"
    grep -qE "wv? $name([^A-Za-z0-9]|\$)" "$HERE/setup-run.sh" || echo "$name: listed and not used" >> "$tmp/bad"
  done < "$tmp/words"
  grep -oE 'wv? [0-9]+\.[a-z0-9]+' "$HERE/setup-run.sh" | cut -d ' ' -f 2 | sort -u > "$tmp/used"
  while read -r name; do
    cut -f 1 "$tmp/words" | grep -qxF "$name" || echo "$name: used and not listed" >> "$tmp/bad"
  done < "$tmp/used"
  [ -n "$(block "$PAGE" "$BLOCK_HEADING")" ] || echo "no sh block under \"$BLOCK_HEADING\"" >> "$tmp/bad"
  { [ "$(w 10.button)" = "$GO_ON" ] && [ "$(w 10.decline)" = "$DECLINE" ]; } \
    || echo "setup-parts.sh says other words of the window's buttons than this script lists" >> "$tmp/bad"
  if [ -s "$tmp/bad" ]; then
    cat "$tmp/bad"
    rm -rf "$tmp"
    echo "the page and the script differ"
    exit 1
  fi
  echo "the page and the script name the same steps, commands and words"
  rm -rf "$tmp"
  exit 0
}

# -- arguments -----------------------------------------------------------------------------------------------------------------
usage() {
  cat <<'USAGE'
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/setup-run.sh
      sets pledge up from the site bundle in Downloads in a state directory of its own, looks at what that made, and
      retires it all. The one-time code is typed at the terminal when pledge asks for it; it is no argument
  sh crates/p-ledge/mac/hand-test/setup-run.sh --undo
      retires what an earlier run left, and says what is still there
  sh crates/p-ledge/mac/hand-test/setup-run.sh --check-pages
      compares the script with its page and runs nothing else
  For a test and for a script that calls this one; without them they are found:
  --bundle FILE    the site bundle
  --tag TAG        the release the installed package is of, a tag of this checkout
  --pledge PATH    the pledge to run; /usr/local/bin/pledge, the package's, if not given (also for --undo)
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run BUNDLE_AT='' PERSON='' SITE='' TAG='' BROKER='' VPN=0 BACKUP=0 PLEDGE=/usr/local/bin/pledge ANY_OS=0 COMMIT12=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle) [ "$#" -ge 2 ] || refuse "--bundle needs the bundle's path"; BUNDLE_AT=$2; shift 2 ;;
    --tag) [ "$#" -ge 2 ] || refuse "--tag needs the release's tag"; TAG=$2; shift 2 ;;
    --pledge) [ "$#" -ge 2 ] || refuse "--pledge needs a path"; PLEDGE=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --check-pages) check_page ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/setup.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
# Where the answers are typed: the terminal. Only a test of this script gives another.
TTY=${SETUP_RUN_TTY:-/dev/tty}

FOUND=$(mktemp -d "${TMPDIR:-/tmp}/setup-found.XXXXXX") || refuse "cannot make a temporary directory"
trap 'rm -rf "${FOUND:?}"' EXIT
if [ "$MODE" = run ]; then
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/setup-run.sh --undo"
  for tool in git perl codesign launchctl pgrep pkill mktemp awk sed grep find tee stty cmp; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
  ( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal for the one-time code: run it in Terminal"
  case "$PLEDGE" in /*) ;; *) refuse "--pledge takes an absolute path" ;; esac
  case "$PLEDGE" in *[!A-Za-z0-9._/@+-]*) refuse "--pledge may hold letters, digits and . _ / @ + - only" ;; esac
  [ -f "$PLEDGE" ] && [ -x "$PLEDGE" ] || refuse "$PLEDGE is no program: the package of the release is not installed"
  # setup registers pact with Claude Code where it finds `claude`; this run must not touch that.
  [ -z "$(PATH=/usr/bin:/bin:/usr/sbin:/sbin command -v claude 2> /dev/null)" ] || refuse "a claude is on the path this run gives pledge setup: it would register pact with it"
  the_release
  the_bundle
fi

RECORD=$RECORDS/setup-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/setup-run.XXXXXX") || refuse "cannot make a temporary directory"
: > "$WORK/verdicts"
BUNDLE=''
if [ "$MODE" = run ]; then
  # The page's line takes the path unquoted: a copy under a name without blanks.
  BUNDLE=$WORK/given.pledge
  cp "$BUNDLE_AT" "$BUNDLE" || refuse "cannot copy $BUNDLE_AT"
  cp "$FOUND/facts" "$WORK/facts"
  exec 3< "$TTY" || refuse "cannot read $TTY"
fi
rm -rf "${FOUND:?}"
trap - EXIT
# What the terminal's modes were: pledge turns the echo off for the code, and a pledge that is ended does not turn it on.
TTYMODES=$(stty -g < "$TTY" 2> /dev/null || true)

STARTED=0 STEP='' RAN=' ' RC=0 DIFF=0 DIFFS=0 R='' SERVING=0 SHOWN=0 FINGERPRINT='' RETIRED=0 LEFT=0 WINDOW='' GONE=0 WRONG=0 ANSWER=''

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }
quote() { sed 's/^/  | /' "$1" | tee -a "$RECORD"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  [ -z "$TTYMODES" ] || stty "$TTYMODES" < "$TTY" 2> /dev/null
  rm -rf "$WORK"
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

save() { { printf "R='%s'\nPLEDGE='%s'\nSITE='%s'\n" "$R" "$PLEDGE" "$SITE"; } > "$STATE"; }

# run LINE: shows it as the page has it and runs it as the shell reads it; RC its status, what it printed in $WORK/out.
run() {
  say "+ $1"
  : > "$WORK/out"
  echo 255 > "$WORK/rc"
  { ( eval "$1" ) < /dev/null 2>&1; echo "$?" > "$WORK/rc"; } | tee -a "$RECORD" "$WORK/out"
  [ -z "$(tail -c 1 "$WORK/out")" ] || say ""
  RC=$(cat "$WORK/rc")
  say "(exit $RC)"
}

begin() { STEP=$1; DIFF=0; : > "$WORK/seen"; say ""; say "== step $STEP"; }
differ() { DIFF=1; DIFFS=$((DIFFS + 1)); say "differs: $*"; printf '%s: differs: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }
see() { say "to see: $*"; printf '%s: to see: %s\n' "$STEP" "$*" >> "$WORK/seen"; }
finish() {
  if [ "$DIFF" = 0 ]; then say "as expected"; echo "$STEP: as expected" >> "$WORK/verdicts"; fi
  cat "$WORK/seen" >> "$WORK/verdicts"
  RAN="$RAN$STEP "
  STEP=''
}

# stop WORDS: among the steps: then the undo, what was not run, status 1.
stop() {
  say "STOP: $*"
  if [ "$STARTED" = 0 ]; then say "NOT DONE: nothing was run"; leave 1; fi
  if [ -n "$STEP" ]; then
    printf '%s: STOP: %s\n' "$STEP" "$*" >> "$WORK/verdicts"
    cat "$WORK/seen" >> "$WORK/verdicts"
    RAN="$RAN$STEP "
  fi
  abandon "$1"
}

# said: what the last command printed, on one line.
said() {
  if [ -s "$WORK/out" ]; then grep -v '^$' "$WORK/out" | tail -n 4 | awk 'NR > 1 { printf " / " } { printf "%s", $0 } END { print "" }'
  else echo "nothing (exit $RC)"; fi
}
has() { grep -qF -- "$1" "$WORK/out"; }
expect() { has "$1" || differ "expected \"$1\"; it said: $(said)"; }
refuse_words() { ! has "$1" || differ "it said \"$1\": $(said)"; }
expect_silent() { { [ "$RC" = 0 ] && [ ! -s "$WORK/out" ]; } || differ "expected no output; it said: $(said) (exit $RC)"; }
# expect_count N WORDS: N lines hold WORDS.
expect_count() {
  found=$(grep -cF -- "$2" "$WORK/out")
  [ "$found" = "$1" ] || differ "expected $1 lines with \"$2\", found $found; it said: $(said)"
}
# expect_entries N NAME: N lines of pledge history are the event NAME (a line is: time, #seq, event, the name).
expect_entries() {
  found=$(awk -v t="$2" '$3 == "event" && $4 == t' "$WORK/out" | wc -l | tr -d ' ')
  [ "$found" = "$1" ] || differ "expected $1 entries of type $2, found $found"
}
# must: the last command has to have succeeded, since nothing after it could run.
must() { [ "$RC" = 0 ] || stop "step $STEP failed (exit $RC): $(said)"; }

# serving: pledge serve, up to the line that it serves.
serving() {
  serve_start "$(w 7.run)" || return 1
  await "$WORK/serve.out" "$(w 7.serving)" "$HANG_GUARD" "$WORK/serve.rc"
}

# own_fingerprints: of what pledge keys list printed in $WORK/out, the fingerprints of the keys that are pledge's own.
# The key holder lists every key of its group, the person's own pledge's among them, and those are marked not-own: this
# run never touches one.
own_fingerprints() {
  awk '/^(shared|bound|confirmed|automatic|delegation|connection) / { fp = $2; next }
       /^        / && fp != "" { if ($0 !~ /not-own/) print fp; fp = "" }' "$WORK/out"
}

# retire_own_keys: retires each key that pledge made in this run's state directory, one by one; RETIRED counts them.
# The key holder asks the person itself, with a prompt that names the key.
retire_own_keys() {
  RETIRED=0
  count=0
  while [ "$count" -lt 12 ]; do
    count=$((count + 1))
    run "$(w 9.run)"
    FINGERPRINT=$(own_fingerprints | head -n 1)
    [ -n "$FINGERPRINT" ] || return 0
    say "The Mac asks for your touch or password; the prompt names: $(w 19.question) $FINGERPRINT (it is deleted)"
    say "Give it only if it names that."
    beside /dev/null "$(w 19.run)"
    ended 120 "keys retire .*--state-dir $R/state "
    if [ "$RC" = 0 ]; then
      RETIRED=$((RETIRED + 1))
    else
      differ "the key $FINGERPRINT was not retired: $(said)"
      LEFT=1
      return 1
    fi
  done
  differ "more keys than any setup makes"
  LEFT=1
}
# retire_vpn_key: retires the VPN key where there is one.
retire_vpn_key() {
  [ -e "$R/state/vpn/key.pk8" ] || return 0
  say "The Mac asks for your touch or password; the prompt names: $(wv 20.question)"
  say "Give it only if it names that."
  beside /dev/null "$(w 20.run)"
  ended 120 "keys retire vpn .*--state-dir $R/state "
  if [ "$RC" != 0 ]; then
    differ "the VPN key was not retired: $(said)"
    LEFT=1
    return 1
  fi
}

# -- the steps -----------------------------------------------------------------------------------------------------------------
s_1() {
  begin 1
  run "$(w 1.run)"
  expect "$(w 1.says) $TAG, $(w 1.from) $COMMIT12)"
  [ "$DIFF" = 0 ] || stop "this pledge is not the release $TAG: the package of that release is to be installed"
  finish
}
s_2() {
  begin 2
  run "$(w 2.run)"
  expect "$(w 2.valid)"; expect "$(w 2.satisfies)"
  [ "$DIFF" = 0 ] || stop "this pledge is not the signed one"
  finish
}
s_3() {
  begin 3
  run "$(w 3.run)"
  expect "$(w 3.identifier)"; expect "$(w 3.flags)"; expect "$(w 3.team)"
  see "$(grep -F "$(w 3.team)" "$WORK/out" | head -n 1)"
  [ "$DIFF" = 0 ] || stop "this pledge is not the one the package installs"
  finish
}
# service ROLE: the launch agent of the package for the person, loaded and pointing at the holder inside the bundle.
service() {
  if has "$(w 4.missing)"; then
    differ "the service $1 is not loaded in this session: $(said)"
    stop "the package's services are not loaded: log out and in again, or bootstrap the two property lists of the package, then run again"
  fi
  expect "$(w 4.program) $LIB/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"
}
s_4() { begin 4; run "$(w 4.run)"; service asking; finish; }
s_5() { begin 5; run "$(w 5.run)"; service automatic; finish; }
s_6() {
  begin 6
  run "$(w 6.run)"
  expect_silent
  must
  cmp -s "$BUNDLE" "$R/bundle.pledge" || differ "the copy is not the bundle"
  finish
}
s_7() {
  begin 7
  if ! serving; then
    sleep 1
    serve_show
    see "pledge's words: $(grep '^pledge' "$WORK/serve.out" | tail -n 1)"
    stop "pledge serve ended or does not say that it serves"
  fi
  sleep 1
  serve_show
  cp "$WORK/serve.out" "$WORK/out"
  expect "$(w 7.directories)"; expect "$(w 7.notice)"
  finish
}
s_8() {
  begin 8
  run "$(w 8.run)"
  expect "$(w 8.person)"; expect "$(w 8.broker)"
  finish
}
s_9() {
  begin 9
  run "$(w 9.run)"
  must
  others=$(grep -c 'not-own' "$WORK/out")
  see "$others keys of the holder's group are not this run's: they are the person's own pledge's, and this run never touches one"
  finish
}
s_10() {
  begin 10
  title=$(wv 10.title)
  labels=$(w 10.labels)
  if [ "$VPN" = 1 ]; then title="$title$(w 10.vpn)"; labels="$labels$(w 10.client)"; fi
  if [ "$BACKUP" = 1 ]; then title="$title$(w 10.backup)"; labels="$labels$(w 10.lines)"; fi
  say "The bundle is for $PERSON at the site $SITE, broker $BROKER. If that is not whom you meant, press $(w 10.decline) in the window."
  setup_question "$(w 10.run)" "setup $R/bundle.pledge" "$BUNDLE_AT" "$title" "$labels" "$(wv 10.title)"
  ! grep -qF -- "$(w 10.terminal)" "$WORK/serve.out" || differ "pledge serve asked on its terminal, not in its window"
  [ "$RC" = 0 ] || { differ "pledge setup ended with status $RC: $(said)"; stop "the setup did not go as the bundle says"; }
  expect "$(w 10.code)"; expect "$(wv 10.done)"; expect "$(wv 10.send)"; expect "$(w 10.agent)"; expect "$(w 10.mcp)"
  see "$(grep -F "$(w 10.agent)" "$WORK/out" | head -n 1 | sed 's/.*\(IdentityAgent\)/\1/')"
  refuse_words "Registering pact with Claude Code"
  if has "$(w 10.pinned)"; then see "the site pins another release than this package: $(grep -F "$(w 10.pinned)" "$WORK/out" | head -n 1)"; fi
  asked_after "Did the Mac ask for your touch or password after you pressed $(w 10.button)?"
  anchors "$WORK/facts"
  [ "$DIFF" = 0 ] || stop "the setup did not go as the bundle says"
  finish
}
s_11() {
  begin 11
  run "$(w 11.run)"
  expect "$(w 11.mode)"
  finish
}
s_12() {
  begin 12
  run "$(w 12.run)"
  expect "$(wv 12.person)"; expect "$(wv 12.site)"
  for purpose in $(w 12.keys); do
    grep -Eq "^  $purpose +$(w 12.fingerprint)" "$WORK/out" || differ "no line of the key $purpose with its fingerprint"
  done
  if [ "$VPN" = 1 ]; then
    grep -q "^$(w 12.vpn)" "$WORK/out" || differ "no line about the VPN"
    expect "$(w 12.nocert)"
  else
    ! grep -q "^$(w 12.vpn)" "$WORK/out" || differ "a line about the VPN, and --vpn was not given"
  fi
  see "$(grep "^$(w 12.broker)" "$WORK/out" | head -n 1)"
  finish
}
s_13() {
  begin 13
  run "$(w 13.run)"
  expect_count $((4 + BACKUP)) "$(w 13.usable)"
  expect_count 2 "$(w 13.presence)"
  expect_count $((2 + BACKUP)) "$(w 13.none)"
  if [ "$VPN" = 1 ]; then expect "$(w 13.vpn)"; else refuse_words "vpn     "; fi
  if [ "$BACKUP" = 1 ]; then
    backup_key_enrolled
    bound_key_kept_from_agent_sock
  fi
  finish
}
# backup_key_enrolled: of what pledge keys list printed in $WORK/out, the run's own key "bound" is the key the enrolment
# request names, so that the site is told the key that is there.
backup_key_enrolled() {
  name=mac_backup_key_is_the_enrolled_bound_key
  asked=$(requested_backup_key "$R/$PERSON-$SITE.enrolment")
  held=$(awk '/^bound / { key = $3 " " $4; next }
              /^        / && key != "" { if ($0 !~ /not-own/) print key; key = "" }' "$WORK/out")
  if [ -z "$asked" ]; then differ "$name: the enrolment request names no backup_key"
  elif [ "$asked" != "$held" ]; then differ "$name: the request names $asked, the key \"bound\" is ${held:-not there}"
  else say "$name: the request names the key of the line \"bound\""
  fi
}
# bound_key_kept_from_agent_sock: the key "bound", which backup_key_enrolled left in $held, is not listed on this run's
# agent.sock, is not signed with there, and the record says why: a release's pledge offers it over its XPC service only.
bound_key_kept_from_agent_sock() {
  name=bound_key_not_on_agent_sock
  [ -n "$held" ] || { differ "$name: there is no key \"bound\" to ask about"; return; }
  run "perl \"\$HERE/agent-ask.pl\" \$R/run/agent.sock ${held#* } bound-run-agent-sock"
  { [ "$RC" = 0 ] && has "listed no" && has "signed no"; } || { differ "$name: agent.sock lists the key or signs with it: $(said)"; return; }
  run "$PLEDGE history --state-dir $R/state --socket-dir $R/run"
  if grep -Eq 'signing-request refused \(only-over-bound-key-service\) .*namespace=bound-run-agent-sock' "$WORK/out"; then
    say "$name: not listed, refused, and the record says only-over-bound-key-service"
  else
    differ "$name: the record does not say that the request was refused as only-over-bound-key-service"
  fi
}
s_14() {
  begin 14
  run "$(w 14.run)"
  expect "$(w 14.asking)"; expect "$(w 14.automatic)"
  finish
}
s_15() {
  begin 15
  run "$(w 15.run)"
  expect "$(w 15.own)"
  if [ "$VPN" = 1 ]; then expect_count 1 "$(w 15.key)"; else refuse_words "key.pk8"; fi
  see "the files: $(tr '\n' ' ' < "$WORK/out")"
  finish
}
s_16() {
  begin 16
  run "$(w 16.run)"
  { [ "$RC" = 1 ] && [ ! -s "$WORK/out" ]; } || differ "a file under the state directory holds a private key in text: $(said)"
  finish
}
s_17() {
  begin 17
  if [ "$VPN" = 1 ]; then
    run "$(w 17.run)"
    expect_count 1 "$(w 17.dir)"; expect_count 1 "$(w 17.file)"
  else
    see "the bundle has no VPN: nothing to look at"
  fi
  finish
}
s_18() {
  begin 18
  run "$(w 18.run)"
  expect "$(w 18.verified)"
  expect_entries $((4 + BACKUP)) "$(w 18.created)"
  expect_entries 1 "$(w 18.setup)"
  if [ "$VPN" = 1 ]; then expect_entries 1 "$(w 18.vpnkey)"; else expect_entries 0 "$(w 18.vpnkey)"; fi
  finish
}
s_19() {
  begin 19
  retire_own_keys
  [ "$RETIRED" = $((4 + BACKUP)) ] || differ "expected $((4 + BACKUP)) keys retired, there were $RETIRED"
  # What is left must not go with the directory: its record is what says which keys are pledge's own.
  [ "$LEFT" = 0 ] || stop "a key of this run was not retired"
  finish
}
s_20() {
  begin 20
  if [ "$VPN" = 1 ]; then
    retire_vpn_key
    [ "$LEFT" = 0 ] || stop "the VPN key was not retired"
    expect "$(w 20.deleted)"; expect "$(w 20.settings)"
  else
    see "the bundle has no VPN: no VPN key was made"
  fi
  finish
}
s_21() {
  begin 21
  run "$(w 21.run)"
  [ -z "$(own_fingerprints)" ] || differ "keys of this run are left: $(own_fingerprints | tr '\n' ' ')"
  refuse_words "vpn     "
  [ "$DIFF" = 0 ] || stop "a key of this run is left: the directory stays until it is retired"
  finish
}
s_22() {
  begin 22
  if [ "$VPN" = 1 ]; then
    run "$(w 22.run)"
    # The directory may stay, empty: the key, its site file and what pledge kept for it are gone.
    { [ ! -s "$WORK/out" ] || has "$(w 22.none)"; } || differ "something of the VPN key is left: $(said)"
    [ "$DIFF" = 0 ] || stop "the VPN key is left: the directory stays until it is retired"
  else
    see "the bundle has no VPN: nothing to look at"
  fi
  finish
}
s_23() {
  begin 23
  serve_stop
  run "$(w 23.run)"
  [ ! -s "$WORK/out" ] || see "a holder is still there two seconds after pledge ended: $(said)"
  finish
}
s_24() {
  begin 24
  run "$(w 24.run)"
  must
  R=''; rm -f "$STATE"
  finish
}

# -- the end ---------------------------------------------------------------------------------------------------------------------
summary() {
  say ""
  say "== result"
  say "bundle for: $PERSON at the site $SITE"
  say "release: $TAG, commit $COMMIT12"
  say "macOS: $(sw_vers -productVersion 2> /dev/null) ($(sw_vers -buildVersion 2> /dev/null))"
  quote "$WORK/verdicts"
  say "differences: $DIFFS"
  say "Nothing was sent to the site: no enrolment file left this run. If one did, tell an administrator that its keys are retired."
  say "A dialog or prompt this script did not announce is not in the record: say so when you send it."
}

# undo: retires every key this run's pledge made, ends its pledge serve, and removes the directory.
undo() {
  STEP=undo
  LEFT=0
  if [ -n "$R" ] && [ -d "$R/state" ]; then
    serve_end
    if [ -s "$R/state/own-keys.json" ] || [ -e "$R/state/vpn/key.pk8" ]; then
      say "keys are left: pledge serve is started against the state directory of the run to retire them"
      if serving; then
        sleep 1
        serve_show
        retire_own_keys
        retire_vpn_key
        run "$(w 9.run)"
        [ -z "$(own_fingerprints)" ] || LEFT=1
        [ ! -e "$R/state/vpn/key.pk8" ] || LEFT=1
      else
        serve_show
        say "pledge serve does not start: the keys stay"
        LEFT=1
      fi
    fi
    serve_stop
  fi
  if [ "$LEFT" = 0 ] && [ -n "$R" ] && [ -d "$R" ]; then rm -rf "$R" && R=''; fi
  if [ "$LEFT" = 0 ] && [ -z "$R" ]; then rm -f "$STATE"; else save; say "STILL THERE: keys of this run, in $R/state; sh crates/p-ledge/mac/hand-test/setup-run.sh --undo"; fi
  STEP=''
}

abandon() {
  trap '' HUP INT TERM
  STARTED=0
  rest=''
  for step in $PLAN; do
    case "$RAN" in *" $step "*) ;; *) rest="$rest $step" ;; esac
  done
  undo
  summary
  say "STOPPED: $1"
  say "NOT DONE (steps):${rest:- nothing}"
  leave 1
}

interrupted() { trap '' HUP INT TERM; stop "interrupted${STEP:+ in step $STEP}"; }
at_exit() { if [ "$STARTED" = 1 ]; then stop "the script ended by itself, which is its fault"; fi; rm -rf "$WORK"; }

if [ "$MODE" = undo ]; then
  say "== undo"
  if [ -f "$STATE" ]; then . "$STATE"; else say "no earlier run left a state file"; fi
  trap interrupted HUP INT TERM
  undo
  if [ -n "$R" ]; then leave 1; fi
  say "nothing of an earlier run is left"
  leave 0
fi

trap at_exit EXIT
trap interrupted HUP INT TERM
{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "commit of this checkout: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null)"
  echo "release tag $TAG: $(git -C "$ROOT" rev-parse "refs/tags/$TAG^{commit}" 2> /dev/null)"
  echo "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"
  echo "bundle: $BUNDLE_AT; person $PERSON, site $SITE, broker $BROKER, vpn $VPN, backup $BACKUP"
} | while IFS= read -r line; do say "$line"; done
R=$(mktemp -d /tmp/pledge-setup.XXXXXX) || stop "cannot make the state directory"
mkdir -p "$R/state" "$R/run" && chmod 700 "$R" "$R/state" "$R/run" || stop "cannot make $R/state and $R/run"
export PLEDGE BUNDLE PERSON SITE TAG COMMIT12 HOLDER_ID LIB R
STARTED=1
save
for n in $PLAN; do
  # A step that ends the run through stop never comes back.
  "s_$n"
done
STARTED=0
summary
if [ "$DIFFS" = 0 ]; then say "every step as expected, or to see"; leave 0; fi
leave 1
