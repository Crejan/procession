#!/bin/sh
# The operator's hand test of a person's setup on a Mac as one run: the site bundle and its one-time code, `pledge setup`
# against the key holder of the installed package, the four keys in the holder, the VPN key in pledge's file, `pledge
# status` and `pledge keys list`, and then what retires all of it, with one record. ../../doc/setup-on-a-mac.md says what
# each step runs and shows. The commands and the expected words are listed below, and --check-pages holds each to the row
# of its step. It runs against the state directory and the socket directory of its own, never the person's, and against
# any site's broker: the bundle and what is known of it are arguments. The operator's, on a Mac, in a terminal of the
# logged-in session (not over ssh), with the package of a release installed (package-run.sh leaves none), from
# crates/p-ledge/mac:
#   sh hand-test/setup-run.sh --bundle FILE --person NAME --site SITE --tag TAG [--broker HOST:PORT] [--vpn]
#   sh hand-test/setup-run.sh --undo
#   sh hand-test/setup-run.sh --check-pages     (on any machine; runs nothing of the test)
# The one-time code is typed by the operator at the terminal when pledge asks for it: it is no argument. Nothing is sent to
# the site: the enrolment file this makes is deleted with the run.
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

HOLDER_ID=de.c-it-work.procession.pledge.holder
LIB=/usr/local/libexec/pledge
PLAN="1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24"
BLOCK_HEADING='## The values and the state directory'

# What a step runs and what it expects: the step, a dot and a name. Each stands in backquotes in the row of that step on the
# page. $PERSON, $SITE, $BROKER and $R in what a step expects are put in by the script.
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
10.allow Allow? [y/N]
10.title set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection
10.vpn , and the VPN key
10.site site: $SITE
10.person person: $PERSON
10.broker broker:
10.client VPN client CA:
10.tls TLS root:
10.approvals approvals CA:
10.sshca SSH CA:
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
20.question retire the VPN key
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
# wv NAME: the same, with this run's person, site, broker and directory put in.
wv() { w "$1" | sed -e "s|[\$]PERSON|${PERSON:-}|g" -e "s|[\$]SITE|${SITE:-}|g" -e "s|[\$]BROKER|${BROKER:-}|g" -e "s|[\$]R|${R:-}|g"; }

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
usage, from crates/p-ledge/mac:
  sh hand-test/setup-run.sh --bundle FILE --person NAME --site SITE --tag TAG [--broker HOST:PORT] [--vpn] [--pledge PATH]
      sets pledge up from the site bundle FILE in a state directory of its own, looks at what that made, and retires it
      all. The one-time code is typed at the terminal when pledge asks for it; it is no argument
  sh hand-test/setup-run.sh --undo
      retires what an earlier run left, and says what is still there
  sh hand-test/setup-run.sh --check-pages
      compares the script with its page and runs nothing else
  --person NAME, --site SITE   whom the bundle is for and for which site: the question pledge asks must say so
  --tag TAG                    the release the installed package is of, a tag of this checkout
  --broker HOST:PORT           the broker's address as the question must show it (otherwise it is shown only)
  --vpn                        the bundle has a VPN: the question must name the VPN key and show the VPN client CA
  --pledge PATH                the pledge to run; /usr/local/bin/pledge, the package's, if not given
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run BUNDLE='' PERSON='' SITE='' TAG='' BROKER='' VPN=0 PLEDGE=/usr/local/bin/pledge
while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle) [ "$#" -ge 2 ] || refuse "--bundle needs the bundle's path"; BUNDLE=$2; shift 2 ;;
    --person) [ "$#" -ge 2 ] || refuse "--person needs a name"; PERSON=$2; shift 2 ;;
    --site) [ "$#" -ge 2 ] || refuse "--site needs a name"; SITE=$2; shift 2 ;;
    --tag) [ "$#" -ge 2 ] || refuse "--tag needs the release's tag"; TAG=$2; shift 2 ;;
    --broker) [ "$#" -ge 2 ] || refuse "--broker needs HOST:PORT"; BROKER=$2; shift 2 ;;
    --vpn) VPN=1; shift ;;
    --pledge) [ "$#" -ge 2 ] || refuse "--pledge needs a path"; PLEDGE=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --check-pages) check_page ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/setup.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

if [ "$MODE" = run ]; then
  case "$BUNDLE" in /*) ;; *) refuse "--bundle takes an absolute path" ;; esac
  case "$BUNDLE" in *[!A-Za-z0-9._/@+-]*) refuse "--bundle: copy the file to a path with letters, digits and . _ / @ + - only" ;; esac
  case "$PLEDGE" in /*) ;; *) refuse "--pledge takes an absolute path" ;; esac
  case "$PLEDGE" in *[!A-Za-z0-9._/@+-]*) refuse "--pledge may hold letters, digits and . _ / @ + - only" ;; esac
  [ -f "$BUNDLE" ] && [ ! -L "$BUNDLE" ] || refuse "$BUNDLE is no file"
  [ -f "$PLEDGE" ] && [ -x "$PLEDGE" ] || refuse "$PLEDGE is no program: the package of the release is not installed"
  printf '%s\n' "$PERSON" | grep -qx '[a-z][a-z0-9-]*' || refuse "--person is lower-case letters, digits and hyphens"
  printf '%s\n' "$SITE" | grep -qx '[a-z][a-z0-9-]*' || refuse "--site is lower-case letters, digits and hyphens"
  case "$TAG" in release-?*) ;; *) refuse "--tag is a tag release-*" ;; esac
  case "$TAG" in *[!A-Za-z0-9._-]*) refuse "--tag may hold letters, digits and . _ - only" ;; esac
  [ -z "$BROKER" ] || printf '%s\n' "$BROKER" | grep -qx '[A-Za-z0-9.-][A-Za-z0-9.:-]*:[0-9][0-9]*' || refuse "--broker is HOST:PORT"
  COMMIT12=$(git -C "$ROOT" rev-parse --verify --short=12 "refs/tags/$TAG^{commit}" 2> /dev/null) || refuse "this checkout has no tag $TAG"
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh hand-test/setup-run.sh --undo"
  for tool in codesign launchctl pgrep pkill mkfifo mktemp awk sed grep find tee stty; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
  # setup registers pact with Claude Code where it finds `claude`; this run must not touch that.
  [ -z "$(PATH=/usr/bin:/bin:/usr/sbin:/sbin command -v claude 2> /dev/null)" ] || refuse "a claude is on the path this run gives pledge setup: it would register pact with it"
fi

RECORD=$RECORDS/setup-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/setup-run.XXXXXX") || refuse "cannot make a temporary directory"
: > "$WORK/verdicts"
TTY=/dev/tty
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal for the one-time code: run it in Terminal"
# What the terminal's modes were: pledge turns the echo off for the code, and a pledge that is ended does not turn it on.
TTYMODES=$(stty -g < "$TTY" 2> /dev/null || true)

QUESTIONS=0 BEFORE=0 STARTED=0 STEP='' RAN=' ' RC=0 DIFF=0 DIFFS=0 R='' SERVING=0 SHOWN=0 FINGERPRINT='' RETIRED=0 LEFT=0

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

save() { { printf "R='%s'\nPLEDGE='%s'\n" "$R" "$PLEDGE"; } > "$STATE"; }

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

# -- pledge serve and what runs beside the script ---------------------------------------------------------------------------
# serve_start LINE: pledge serve in the background; what it asks is answered through descriptor 4, and only by this script.
serve_start() {
  rm -f "$WORK/serve.rc" "$WORK/serve.in"
  : > "$WORK/serve.out"
  SHOWN=0
  mkfifo "$WORK/serve.in" || return 1
  say "+ $1   (in the background)"
  { ( eval "$1" ) >> "$WORK/serve.out" 2>&1; echo "$?" > "$WORK/serve.rc"; } < "$WORK/serve.in" &
  exec 4> "$WORK/serve.in"
  SERVING=1
}

# serve_show: what pledge serve printed and the record does not have yet.
serve_show() {
  # By bytes: what pledge asks ends in no new line.
  size=$(wc -c < "$WORK/serve.out" | tr -d ' ')
  tail -c "+$((SHOWN + 1))" "$WORK/serve.out" | head -c "$((size - SHOWN))" > "$WORK/serve.new"
  if [ -s "$WORK/serve.new" ]; then
    say "-- from pledge serve:"
    quote "$WORK/serve.new"
    [ -z "$(tail -c 1 "$WORK/serve.new")" ] || say ""
  fi
  SHOWN=$size
}

# await FILE WORDS SECONDS ENDED: until FILE holds WORDS; not once ENDED is there or the time is up.
await() {
  waited=0
  until grep -qF -- "$2" "$1"; do
    { [ ! -s "$4" ] && [ "$waited" -lt "$3" ]; } || return 1
    sleep 1
    waited=$((waited + 1))
  done
}

# serving: pledge serve, up to the line that it serves.
serving() {
  serve_start "$(w 7.run)" || return 1
  await "$WORK/serve.out" "$(w 7.serving)" 40 "$WORK/serve.rc"
}

# serve_end: this run's pledge serve alone, by its state directory; the path is matched as it is written.
serve_end() {
  pattern="serve --state-dir $(printf '%s' "$R" | sed 's/[.+]/\\&/g')/state "
  if pgrep -f "$pattern" > /dev/null 2>&1; then
    pkill -f "$pattern"
    waited=0
    while pgrep -f "$pattern" > /dev/null 2>&1; do
      [ "$waited" -lt 10 ] || { pkill -9 -f "$pattern"; break; }
      sleep 1
      waited=$((waited + 1))
    done
  fi
}
serve_stop() {
  [ -n "$R" ] || return 0
  serve_end
  if [ "$SERVING" = 1 ]; then exec 4>&-; SERVING=0; serve_show; fi
}

# beside IN LINE: runs LINE while the script goes on, with IN as its standard input; ended SECONDS waits for it. What
# the command printed is in $WORK/beside.out, and, where IN is the terminal, on the terminal as it comes: the person
# reads the prompt for the code there.
beside() {
  rm -f "$WORK/beside.rc"
  : > "$WORK/beside.out"
  # The questions asked before the command starts are not its own; counted before it can ask one.
  BEFORE=$(grep -cF -- "$(w 10.allow)" "$WORK/serve.out")
  if [ "$1" = "$TTY" ]; then
    say "+ $2   (in the background; the terminal is its standard input)"
    { { ( eval "$2" ) < "$1" 2>&1; echo "$?" > "$WORK/beside.rc"; } | tee -a "$RECORD" "$WORK/beside.out"; } &
  else
    say "+ $2   (in the background)"
    { ( eval "$2" ) < "$1" > "$WORK/beside.out" 2>&1; echo "$?" > "$WORK/beside.rc"; } &
  fi
}
ended() {
  waited=0
  until [ -s "$WORK/beside.rc" ]; do
    if [ "$waited" -ge "$1" ]; then
      differ "the command did not end within $1 s"
      break
    fi
    sleep 1
    waited=$((waited + 1))
  done
  sleep 1
  cp "$WORK/beside.out" "$WORK/out"
  [ "${2:-}" = quiet ] || quote "$WORK/out"
  RC=$(cat "$WORK/beside.rc" 2> /dev/null || echo 255)
  say "(exit $RC)"
}

# serve_answers GATE SECONDS PATTERN: while the command that runs beside the script has not ended, each question pledge serve asks
# on its terminal is shown, and GATE says whether it is the one expected: only then the answer is y, else n. Nothing else
# answers a question of pledge serve. SECONDS: how long without a question, from the start or the last one, is too long;
# then the command that matches PATTERN is ended.
serve_answers() {
  gate=$1
  asked=$BEFORE
  waited=0
  while [ ! -s "$WORK/beside.rc" ]; do
    found=$(grep -cF -- "$(w 10.allow)" "$WORK/serve.out")
    if [ "$found" -gt "$asked" ]; then
      asked=$((asked + 1))
      sleep 1
      serve_show
      awk -v n="$asked" '/^pledge: presence check$/ { c++ } c == n' "$WORK/serve.out" > "$WORK/question"
      if "$gate" "$WORK/question"; then
        say "the question is the one expected: answering y"
        printf 'y\n' >&4
      else
        say "the question is not the one expected: answering n"
        printf 'n\n' >&4
      fi
      waited=0
    fi
    [ -s "$WORK/serve.rc" ] && { differ "pledge serve ended while the command waited"; break; }
    sleep 1
    waited=$((waited + 1))
    if [ "$waited" -ge "$2" ]; then
      differ "no question and no end within $2 s"
      pkill -f "$3"
      break
    fi
  done
  QUESTIONS=$((asked - BEFORE))
  serve_show
}

# gate_setup QUESTION: the question of the setup is for this person and this site, names the VPN key as the bundle does or
# does not, and shows the broker. The anchors are shown, and only the person can compare them with what the site says.
gate_setup() {
  good=0
  line_is() { grep -qxF -- "$1" "$2" || { differ "the question has no line \"$1\""; good=1; }; }
  line_has() { grep -qF -- "$1" "$2" || { differ "the question has no \"$1\""; good=1; }; }
  if [ "$VPN" = 1 ]; then
    line_is "  $(wv 10.title)$(w 10.vpn)" "$1"
    line_has "    $(w 10.client)" "$1"
  else
    line_is "  $(wv 10.title)" "$1"
    ! grep -qF -- "$(w 10.client)" "$1" || { differ "the question shows a VPN client CA, and --vpn was not given"; good=1; }
  fi
  line_is "    $(wv 10.site)" "$1"
  line_is "    $(wv 10.person)" "$1"
  if [ -n "$BROKER" ]; then line_has "    $(w 10.broker) $BROKER (TLS name" "$1"; else line_has "    $(w 10.broker) " "$1"; fi
  line_has "    $(w 10.tls)" "$1"
  line_has "    $(w 10.approvals)" "$1"
  line_has "    $(w 10.sshca)" "$1"
  return "$good"
}
# gate_key QUESTION: the question names the key that is being retired and no other.
gate_key() { grep -qF -- "$(w 19.question) $FINGERPRINT (it is deleted)" "$1"; }
gate_vpn() { grep -qF -- "$(w 20.question)" "$1"; }

# own_fingerprints: of what pledge keys list printed in $WORK/out, the fingerprints of the keys that are pledge's own.
# The key holder lists every key of its group, the person's own pledge's among them, and those are marked not-own: this
# run never touches one.
own_fingerprints() {
  awk '/^(shared|bound|confirmed|automatic|delegation|connection) / { fp = $2; next }
       /^        / && fp != "" { if ($0 !~ /not-own/) print fp; fp = "" }' "$WORK/out"
}

# retire_own_keys: retires each key that pledge made in this run's state directory, one by one; RETIRED counts them.
# A touch or the login password may be asked for by the holder itself, as the question of pledge serve is answered here.
retire_own_keys() {
  RETIRED=0
  count=0
  while [ "$count" -lt 12 ]; do
    count=$((count + 1))
    run "$(w 9.run)"
    FINGERPRINT=$(own_fingerprints | head -n 1)
    [ -n "$FINGERPRINT" ] || return 0
    beside /dev/null "$(w 19.run)"
    serve_answers gate_key 120 "keys retire $FINGERPRINT"
    ended 5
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
  beside /dev/null "$(w 20.run)"
  serve_answers gate_vpn 120 "keys retire vpn"
  ended 5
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
  say "pledge asks for the one-time code of the bundle, not shown as it is typed: type it, then return."
  say "Then pledge serve asks a question of its own; the script shows it, checks it and answers it."
  say "A system prompt follows (the touch or the login password) for the key holder: that is yours."
  beside "$TTY" "$(w 10.run)"
  serve_answers gate_setup 240 "setup $R/bundle.pledge"
  ended 5 quiet
  [ "$QUESTIONS" -gt 0 ] || differ "pledge serve asked no question on its terminal: the setup was answered elsewhere, and its question was not checked"
  [ "$RC" = 0 ] || { differ "pledge setup ended with status $RC: $(said)"; stop "the setup did not go as the bundle says"; }
  expect "$(w 10.code)"; expect "$(wv 10.done)"; expect "$(wv 10.send)"; expect "$(w 10.agent)"; expect "$(w 10.mcp)"
  see "$(grep -F "$(w 10.agent)" "$WORK/out" | head -n 1 | sed 's/.*\(IdentityAgent\)/\1/')"
  refuse_words "Registering pact with Claude Code"
  if has "$(w 10.pinned)"; then see "the site pins another release than this package: $(grep -F "$(w 10.pinned)" "$WORK/out" | head -n 1)"; fi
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
  expect_count 4 "$(w 13.usable)"
  expect_count 2 "$(w 13.presence)"
  expect_count 2 "$(w 13.none)"
  if [ "$VPN" = 1 ]; then expect "$(w 13.vpn)"; else refuse_words "vpn     "; fi
  finish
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
  expect_entries 4 "$(w 18.created)"
  expect_entries 1 "$(w 18.setup)"
  if [ "$VPN" = 1 ]; then expect_entries 1 "$(w 18.vpnkey)"; else expect_entries 0 "$(w 18.vpnkey)"; fi
  finish
}
s_19() {
  begin 19
  say "The holder may ask for a touch or the login password at each key that asks: that is yours."
  retire_own_keys
  [ "$RETIRED" = 4 ] || differ "expected 4 keys retired, there were $RETIRED"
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
  if [ "$LEFT" = 0 ] && [ -z "$R" ]; then rm -f "$STATE"; else save; say "STILL THERE: keys of this run, in $R/state; in $MAC: sh hand-test/setup-run.sh --undo"; fi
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
  echo "bundle: $BUNDLE; person $PERSON, site $SITE, broker ${BROKER:-not given}, vpn $VPN"
} | while IFS= read -r line; do say "$line"; done
R=$(mktemp -d /tmp/pledge-setup.XXXXXX) || stop "cannot make the state directory"
mkdir -p "$R/state" "$R/run" && chmod 700 "$R" "$R/state" "$R/run" || stop "cannot make $R/state and $R/run"
export PLEDGE BUNDLE PERSON SITE TAG BROKER COMMIT12 HOLDER_ID LIB R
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
