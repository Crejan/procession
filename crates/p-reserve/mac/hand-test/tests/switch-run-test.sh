#!/bin/sh
# switch-run.sh against stand-ins for preserve, pledge and launchctl. It runs on Linux and shows nothing of a Mac: the stand-ins
# do not model preserve, so what the script judges here means nothing. It shows the flow the script must hold whatever
# preserve says:
#   - the order of the takeover record's point 5: the site's path looked at, preserve's agent stopped, Atticus's confirmations,
#     no restic process, the typed word, adopt, the dry run, the first run, the agent started, Atticus's refusal;
#   - the_switch_deletes_no_key_before_preserve_can_read_the_home: where the daemon's status does not say file_access granted
#     (missing, a status without it), the script stops before it changes anything: no launch agent stopped, no adopt, no key;
#   - switch_deletes_nothing_before_the_typed_word: each stop before the word (a no to Atticus's settings, a restic process,
#     no snapshot of the provider, another word, a repository that opens already) leaves the repository's keys as they were,
#     calls no adopt, and has preserve's launch agent running again (or never stopped);
#   - an interruption after the word says what was done and what is next, and the same command goes on from there without
#     asking again what it asked before (adopt is run again; a no to the dry run is not an end);
#   - Atticus's password reaches preserve's standard input and no file, record or output of the script.
#   sh crates/p-reserve/mac/hand-test/tests/switch-run-test.sh
# SWITCH_TEST_SH names another shell to run the script with (`bash --posix` is nearer to the sh of a Mac).
set -u
LC_ALL=C
export LC_ALL
unset CDPATH SSH_CONNECTION SSH_TTY

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
SHELL_UNDER_TEST=${SWITCH_TEST_SH:-sh}
HANG_GUARD=120
export HANG_GUARD
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d /tmp/switch-test.XXXXXX) || exit 2
DAEMON=''
trap '[ -z "$DAEMON" ] || kill "$DAEMON" 2> /dev/null; rm -rf "${T:?}"' EXIT
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

REPO=$T/repo STUBS=$T/stubs SYS=$T/sys ST=$T/state
export HOME=$T/home TMPDIR=$T/tmp T CALLS=$T/calls
PSTATE="$HOME/Library/Application Support/p-reserve"
SITE="$HOME/Library/Application Support/pledge/backup/site.json"
RECORDS=$HOME/procession-archives/hand-checks
SECRET=OLD-PASSWORD-OF-THE-TEST-91c4
AGENT=de.c-it-work.procession.preserve.serve
export SECRET

mkdir -p "$REPO/crates/p-reserve/mac/hand-test" "$STUBS" "$SYS/usr/local/bin" "$SYS/Library/LaunchAgents" "$TMPDIR" \
  "$PSTATE" "$(dirname "$SITE")" "$RECORDS" "$ST" || exit 2
cp "$HERE/../switch-run.sh" "$REPO/crates/p-reserve/mac/hand-test/"
git -C "$REPO" init -q && git -C "$REPO" add -A && git -C "$REPO" -c user.name=t -c user.email=t@invalid commit -qm one || exit 2
HEAD_COMMIT=$(git -C "$REPO" rev-parse HEAD)
export COMMIT12="$(git -C "$REPO" rev-parse --short=12 HEAD)"
: > "$SYS/Library/LaunchAgents/$AGENT.plist"
: > "$PSTATE/repository-password"
printf '{"v":1,"site":"lab","person":"noa","backup":{"host":"backup.invalid","port":23,"user":"u1","path":"repo","host_key":"ssh-ed25519 AAAA"}}\n' > "$SITE"

# The snapshots Atticus wrote, as preserve lists them, and adopt's record.
cat > "$T/snapshots.json" <<'JSON'
{"schema_version":1,"type":"snapshots","snapshots":[
{"id":"a1","time":1760000000,"host":"mac","paths":["/Users/noa"],"tags":[]},
{"id":"a2","time":1761000000,"host":"mac","paths":["/Users/noa"],"tags":[]},
{"id":"a3","time":1762000000,"host":"mac","paths":["/Users/noa"],"tags":[]},
{"id":"a4","time":1763000000,"host":"mac","paths":["/Users/noa"],"tags":[]},
{"id":"a5","time":1764000000,"host":"mac","paths":["/Users/noa"],"tags":[]}]}
JSON
cat > "$T/adopt.json" <<'JSON'
{"schema_version":1,"type":"adopt","target":"site","repository":"r1","version":2,"retire":true,"keys":{"before":["k1"],"after":["k2"],"own":"k2","old":"k1","added":"k2","deleted":"k1","others":0},"snapshots":5,"newest":{"id":"a5","time":"2026-11-24T16:53:20Z","host":"mac","paths":["/Users/noa"],"tags":[],"program_version":"restic 0.17.3"},"parent":{"asked":true,"snapshot":"a5"}}
JSON

stub() { cat > "$1" && chmod 755 "$1"; }
# preserve: the repository is the files of $ST. atticus-key is the key Atticus opens with; preserve-key is preserve's, there
# once adopt has run. Only adopt (the right password on standard input) changes them.
stub "$SYS/usr/local/bin/preserve" <<'STUB'
#!/bin/sh
echo "preserve $*" >> "$CALLS"
st=$T/state
case "$1" in
  snapshots)
    [ ! -e "$st/norepo" ] || { echo "no-repository" >&2; exit 3; }
    [ -e "$st/preserve-key" ] || { echo "wrong-password: the password opens no key" >&2; exit 3; }
    cat "$T/snapshots.json" ;;
  adopt)
    printf "The old program's repository password (it is not shown and not kept): " >&2
    IFS= read -r pw
    [ "$pw" = "$SECRET" ] || { echo "wrong-password: nothing was changed" >&2; exit 3; }
    : > "$st/preserve-key"; rm -f "$st/atticus-key"
    cat "$T/adopt.json" ;;
  prune) echo '{"schema_version":1,"type":"prune","target":"site","dry_run":true,"forgotten":["a1","a2"],"kept":3,"reclaimable_bytes":100}' ;;
  run) echo '{"schema_version":1,"type":"run","outcome":"ok","pairs":[{"source":"home","target":"site","outcome":"ok","added_bytes":1400,"snapshot":"a6"}]}' ;;
esac
STUB
stub "$SYS/usr/local/bin/pledge" <<'STUB'
#!/bin/sh
case "$1" in --version) echo "pledge 0.0.0 (release release-test, built from $COMMIT12)" ;; esac
STUB
stub "$STUBS/launchctl" <<'STUB'
#!/bin/sh
echo "launchctl $*" >> "$CALLS"
mkdir -p "$T/loaded"
case "$1" in
  print) [ -e "$T/loaded/${2##*/}" ] ;;
  bootstrap) name=${3##*/}; : > "$T/loaded/${name%.plist}" ;;
  bootout) rm -f "$T/loaded/${2##*/}" ;;
  list) echo "-	0	de.example.atticus.agent" ;;
esac
STUB
stub "$STUBS/pgrep" <<'STUB'
#!/bin/sh
echo "pgrep $*" >> "$CALLS"
[ -e "$T/restic-running" ]
STUB
stub "$STUBS/sw_vers" <<'STUB'
#!/bin/sh
case "$1" in -productVersion) echo 15.0 ;; *) echo 24A ;; esac
STUB

# preserve's daemon, as far as the script asks it: hello, status (file_access from the file $T/file_access, left out where the
# file is not there) and jobs (none). It lives for the test and is ended with it.
perl -MIO::Socket::UNIX -MJSON::PP -e '
  $SIG{ALRM} = sub { exit }; alarm 600; my $j = JSON::PP->new;
  my $s = IO::Socket::UNIX->new(Local => $ARGV[0], Listen => 4) or die "$!\n";
  while (my $c = $s->accept) {
    $c->autoflush(1);
    while (defined(my $l = <$c>)) {
      my $m = eval { $j->decode($l) } or next;
      if ($m->{type} eq "hello") { print $c $j->encode({ type => "hello" }), "\n"; next }
      my %r = $m->{type} eq "jobs" ? (jobs => []) : ();
      if ($m->{type} eq "status" && open my $f, "<", "$ENV{T}/file_access") { chomp(my $v = <$f>); $r{file_access} = $v }
      print $c $j->encode({ id => $m->{id}, result => \%r }), "\n";
    }
    close $c;
  }' "$PSTATE/p-reserve.sock" &
DAEMON=$!
n=0
while [ ! -S "$PSTATE/p-reserve.sock" ] && [ "$n" -lt 50 ]; do sleep 0.1; n=$((n + 1)); done
[ -S "$PSTATE/p-reserve.sock" ] || { echo "the stand-in daemon did not start"; exit 2; }

# seed: the Mac before the switch: Atticus's key is the only key, preserve's agent runs, the session's record is there.
seed() {
  rm -rf "${ST:?}" "${T:?}/loaded" "${T:?}/restic-running"
  mkdir -p "$ST" "$T/loaded"
  : > "$ST/atticus-key"
  : > "$T/loaded/$AGENT"
  echo granted > "$T/file_access"
  rm -f "$RECORDS"/switch* "$RECORDS"/first-backup-*.log
  { echo "the site's path, read only with your own target: wrong-password"; echo "== result"
    echo "first: as expected"; echo "account: as expected"; echo "refusals: as expected"; echo "commit: $HEAD_COMMIT"
  } > "$RECORDS/first-backup-20261218T100000Z.log"
  : > "$CALLS"
  : > "$T/shown"
}
# answers LINE...: what the person types, one line each; the password of Atticus is one of them, which preserve reads.
answers() { printf '%s\n' "$@" > "$T/answers"; }
script() {
  ( ulimit -t 120; ulimit -f 40000
    export PATH="$STUBS:$PATH" SWITCH_ROOT="$SYS" SWITCH_TTY="$T/answers" SWITCH_SHOWN="$T/shown" SWITCH_WAIT=0 SWITCH_POLL=1
    time_limit "$HANG_GUARD" $SHELL_UNDER_TEST "$REPO/crates/p-reserve/mac/hand-test/switch-run.sh" --any-os "$@" > "$T/out" 2>&1 )
}
record() { ls "$RECORDS"/switch-*.log | tail -n 1; }
called() { grep -q "$1" "$CALLS"; }
# line_of WORDS: the first line of CALLS with the words.
line_of() { grep -n "$1" "$CALLS" | head -n 1 | cut -d : -f 1; }
in_order() {
  last=0
  for words in "$@"; do
    n=$(line_of "$words")
    [ -n "$n" ] && [ "$n" -gt "$last" ] || return 1
    last=$n
  done
}
untouched() { [ -e "$ST/atticus-key" ] && [ ! -e "$ST/preserve-key" ]; }
agent_runs() { [ -e "$T/loaded/$AGENT" ]; }
no_password_written() { ! grep -rq "$SECRET" "$HOME" "$TMPDIR" "$T/out" "$T/shown" "$CALLS"; }

NAME=switch_deletes_nothing_before_the_typed_word
PRE=''

echo "-- the whole switch"
seed
answers y y y y switch "$SECRET" go y y
script
RC=$?
check "it ends 0, as expected, and no shell error" \
  '[ "$RC" = 0 ] && grep -q "^adopted_repository_opens_only_for_preserve: as expected$" "$(record)"'
check "no shell error or break-off" '! grep -Eq "parameter not set|unbound variable|[Ss]yntax error|: not found|command not found|bad substitution|^STOP:" "$T/out"'
check "the order is the record's: look, agent stopped, no restic, adopt, dry run, first run, agent started" \
  'in_order "preserve snapshots" "launchctl bootout" "pgrep -x restic" "preserve adopt site --retire" "preserve prune site --dry-run" "preserve run" "launchctl kickstart"'
check "Atticus's key is gone, preserve's is there, preserve's agent runs, and the run left no state" \
  '[ ! -e "$ST/atticus-key" ] && [ -e "$ST/preserve-key" ] && agent_runs && [ ! -e "$RECORDS/switch.state" ]'
check "the record holds the property, the commit, adopt's ids, the dry run's counts and the first run" \
  'r=$(record); grep -q "^hand check: adopted_repository_opens_only_for_preserve$" "$r" && grep -q "^commit: $HEAD_COMMIT$" "$r" \
    && grep -q "key deleted: k1" "$r" && grep -q "would forget 2, keep 3" "$r" && grep -q "1400 bytes added" "$r"'
check "Atticus's password is in no file, record or output of the run" 'no_password_written'

echo "-- without Full Disk Access"
for state in missing unknown absent; do
  seed
  if [ "$state" = absent ]; then rm "$T/file_access"; else echo "$state" > "$T/file_access"; fi
  answers y y y y switch "$SECRET"
  script
  RC=$?
  check "the_switch_deletes_no_key_before_preserve_can_read_the_home: file_access $state: ends 1 naming the grant, nothing stopped, asked or adopted, the keys as they were, no state left" \
    '[ "$RC" = 1 ] && grep -q "Full Disk Access" "$T/out" && ! called "launchctl bootout" && ! called "pgrep" && ! called "preserve adopt" \
      && untouched && agent_runs && [ ! -e "$RECORDS/switch.state" ] && ! grep -q "step 1" "$T/out"'
done

echo "-- stops before the typed word"
stop_case() {
  # stop_case WHAT LINE... : the answers; the run stops, and nothing of the repository changed.
  what=$1
  shift
  seed
  [ -z "$PRE" ] || eval "$PRE"
  answers "$@"
  script
  RC=$?
  check "$NAME: $what: ends 1, adopt is never called, the keys are as they were, preserve's agent runs, no state is left" \
    '[ "$RC" = 1 ] && ! called "preserve adopt" && untouched && agent_runs && [ ! -e "$RECORDS/switch.state" ]'
}
stop_case "Atticus's repository is not the site's" n
stop_case "Atticus's schedule is not off" y n
stop_case "Atticus's last backup has not ended" y y n
PRE=': > "$T/restic-running"'
stop_case "a restic process runs" y y y
PRE=''
stop_case "the provider's snapshot is not taken" y y y n
stop_case "another word is typed" y y y y yes
seed
: > "$ST/preserve-key"
answers y y y y switch
script
RC=$?
check "$NAME: a repository that preserve's password opens already is not touched, and its agent was never stopped" \
  '[ "$RC" = 1 ] && ! called "preserve adopt" && ! called "launchctl bootout" && agent_runs && grep -q "nothing to adopt" "$T/out"'
seed
rm "$RECORDS"/first-backup-*.log
script
RC=$?
check "$NAME: without the session's record the script starts nothing" '[ "$RC" = 2 ] && [ ! -s "$CALLS" ]'

echo "-- after the typed word"
seed
answers y y y y switch WRONG-PASSWORD
script
RC=$?
check "a wrong password ends the run with adopt's word, the keys unchanged, preserve's agent still stopped, the state kept" \
  '[ "$RC" = 1 ] && untouched && ! agent_runs && [ -e "$RECORDS/switch.state" ] && grep -q "wrong-password" "$T/out" && grep -q "^next: step 4" "$T/out"'
answers "$SECRET" go y y
script
RC=$?
check "the same command goes on at adopt, asks nothing of what it asked, and finishes" \
  '[ "$RC" = 0 ] && [ "$(grep -c "preserve adopt" "$CALLS")" = 2 ] && [ "$(grep -c "pgrep" "$CALLS")" = 1 ] && agent_runs && [ ! -e "$ST/atticus-key" ] && [ ! -e "$RECORDS/switch.state" ]'
check "the one record has both runs" '[ "$(ls "$RECORDS"/switch-*.log | wc -l | tr -d " ")" = 1 ] && grep -q "^resumed: " "$(record)"'
check "the password is in no file, record or output, in either run" 'no_password_written'

seed
answers y y y y switch "$SECRET" no
script
RC=$?
check "a no to the dry run keeps the agent stopped, forgets nothing, and tells how to set the retention" \
  '[ "$RC" = 1 ] && [ -e "$RECORDS/switch.state" ] && ! agent_runs && ! called "preserve run" && grep -q "^\[site.retention\]$" "$T/out" && grep -q "^next: step 5" "$T/out"'
answers go y y
script
RC=$?
check "the run after it does not adopt again, and goes through" \
  '[ "$RC" = 0 ] && [ "$(grep -c "preserve adopt" "$CALLS")" = 1 ] && called "preserve run" && agent_runs'

echo "-- Atticus still writes after the switch"
seed
answers y y y y switch "$SECRET" go "it started a backup" y
script
RC=$?
check "what the person saw instead of a refusal is a difference, and the property is not as expected" \
  '[ "$RC" = 1 ] && grep -q "DIFFERS   Atticus.s next start" "$T/out" && grep -q "^adopted_repository_opens_only_for_preserve: differs$" "$(record)"'

echo
if [ "$FAILS" = 0 ]; then echo "all passed"; exit 0; fi
echo "$FAILS failed; the last output:"
tail -n 40 "$T/out"
exit 1
