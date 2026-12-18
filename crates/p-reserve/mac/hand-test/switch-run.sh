#!/bin/sh
# The operator's hand step that switches a Mac from its old backup program (Atticus) to preserve in the repository Atticus
# made: preserve takes the repository over by adding its own key, and the key Atticus opens it with is deleted. It is once per
# repository, and it cannot be undone from the typed word on: Atticus can neither back up nor prune afterwards. The
# accepted records are crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md
# (the order, point 5) and doc/adr/a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it.md
# (section 3: it is its own script, after the session). The hand check is adopted_repository_opens_only_for_preserve.
#
# It runs against YOUR OWN pledge and preserve, in the repository at the site's path (the target's backup.path). Before it can
# run, in this order (the session's last lines say so where its record allows):
#   1. the session (sh ci/hand-test/session.sh --rc 2) has run for this commit: its first-backup record shows first, account
#      and refusals as expected, and says that the site's path answered wrong-password (preserve's password opens no key there yet);
#   2. the release's package of this commit is installed for keeps (doc/mvp-install.md, section 2), pledge set up and enrolled;
#   3. a snapshot of the provider's box is taken (the script asks before the typed word, it cannot see it).
# The script finds the rest itself: the checkout's commit, the target, the record, whether the site's path opens, whether a
# restic process runs. You are asked only what the Mac alone shows: Atticus's own settings, the box's snapshot, Atticus's
# password (typed at preserve's own prompt, never to this script), the judgement of the dry run's list, and Atticus's refusal.
#
# On the Mac, in Terminal of the logged-in session (not over ssh), from the root of the checkout:
#   sh crates/p-reserve/mac/hand-test/switch-run.sh
# The same command goes on after a stop or an interruption: before the typed word nothing is left behind (preserve's launch
# agent is started again, and the script says that Atticus's schedule and prune are to be switched on again in Atticus); from the
# typed word on it says what was done and which step is next, and a second run starts at that step. --any-os is for its test
# (tests/switch-run-test.sh); SWITCH_ROOT, SWITCH_TTY, SWITCH_SHOWN, SWITCH_WAIT and SWITCH_POLL too.
#
# The order (record point 5; the numbers are the record's). Before step 1 the daemon's status must say file_access granted
# (Full Disk Access of preserve): the session's removal of the package reset it, and without it the first run after the
# deleted key would back up nothing. The script stops there, before it has changed anything, naming the grant.
#   1  preserve's launch agent is stopped (a job of its daemon that is running stops the script first, nothing changed).
#   2  you say that Atticus's repository is the site's, that Atticus's scheduled backups and its own prune are off with its
#      agent left running, and that its last backup has ended.
#   3  no restic process runs (looked at for up to 10 minutes).
#      then: the provider's snapshot (you say it is taken) and the typed word `switch`.
#   4  preserve adopt site --retire: Atticus's password typed at preserve's prompt, the device owner's yes; preserve's key is
#      added and proven, Atticus's key deleted. preserve then lists the snapshots Atticus wrote.
#   5  preserve prune site --dry-run: per group of host and path what it would forget; you judge it before anything is forgotten.
#   6  preserve run (the first backup after the switch), then preserve's launch agent is started.
#   7  you start a backup in Atticus: it ends with its repository refusing its password.
#
# The record, ~/procession-archives/hand-checks/switch-<time>.log, holds the property, the date, the commit, the macOS
# version, adopt's record (repository id and version, the key ids before and after, the one added and the one deleted, the
# snapshots, the newest one's time, host, paths, tags and program_version, whether a parent is found), the dry run's counts
# per group and your yes, the first run's outcome, duration, bytes added and whether it had a parent, your answers to steps 2 and
# 7, and the result. No password and no key value: adopt gives none, and the script never reads Atticus's password.
#
# Exit code: 0 the property is as expected; 1 it differed, was not shown, or the switch stopped (the output says where);
# 2 it could not start, nothing was changed.
set -u
umask 022
LC_ALL=C
export LC_ALL
unset CDPATH CARGO_TARGET_DIR

PROPERTY=adopted_repository_opens_only_for_preserve
PRESERVE_AGENT=de.c-it-work.procession.preserve.serve

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was changed" >&2; exit 2; }

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2

ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --any-os) ANY_OS=1; shift ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

[ -n "${HOME:-}" ] || refuse "HOME is not set"
SYS=${SWITCH_ROOT:-}
TTY=${SWITCH_TTY:-/dev/tty}
SHOWN=${SWITCH_SHOWN:-/dev/tty}
RESTIC_WAIT=${SWITCH_WAIT:-600}
POLL=${SWITCH_POLL:-5}
UID_NOW=$(id -u) || exit 2
tmp=${TMPDIR:-/tmp}
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/switch.state
PRES=$SYS/usr/local/bin/preserve
PLEDGE=$SYS/usr/local/bin/pledge
AGENTS=$SYS/Library/LaunchAgents
PSTATE="$HOME/Library/Application Support/p-reserve"
CONFIG=$PSTATE/p-reserve.toml
SOCKET=$PSTATE/p-reserve.sock
SITE_JSON="$HOME/Library/Application Support/pledge/backup/site.json"
RUN_LIMIT=${SWITCH_RUN_LIMIT:-14400}

# json FILE PATH: the value at the dotted PATH; nothing and 1 where there is none.
json() {
  perl -MJSON::PP -e '
    open my $f, "<", $ARGV[0] or exit 1; local $/; my $d = eval { JSON::PP->new->utf8->decode(scalar <$f>) };
    exit 1 unless defined $d;
    for my $k (split /\./, $ARGV[1]) {
      $d = ref $d eq "ARRAY" ? $d->[$k] : ref $d eq "HASH" ? $d->{$k} : undef; exit 1 unless defined $d;
    }
    binmode STDOUT, ":utf8";
    print ref $d ? JSON::PP->new->canonical->encode($d) : $d, "\n"' "$1" "$2"
}
site() { json "$SITE_JSON" "backup.$1"; }
# limit SECONDS COMMAND...: the command, ended after SECONDS. macOS has no `timeout`.
limit() { perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV; exit 127' "$@"; }
loaded() { launchctl print "gui/$UID_NOW/$1" > /dev/null 2>&1; }
agent_up() {
  loaded "$1" || launchctl bootstrap "gui/$UID_NOW" "$AGENTS/$1.plist" || return 1
  launchctl kickstart -k "gui/$UID_NOW/$1"
}

# -- the start: nothing is changed before all of it holds ---------------------------------------------------------------------------
[ "$ANY_OS" = 1 ] || [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$UID_NOW" != 0 ] || refuse "run this in your own account, not as root"
[ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
for tool in git perl launchctl pgrep; do
  command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not there"
done
HEAD_COMMIT=$(git -C "$ROOT" rev-parse --verify HEAD 2> /dev/null) || refuse "$ROOT is no git checkout with a commit"
COMMIT12=$(git -C "$ROOT" rev-parse --short=12 HEAD)
[ -z "$(git -C "$ROOT" status --porcelain -- crates Cargo.lock Cargo.toml)" ] \
  || refuse "crates, Cargo.lock or Cargo.toml differ from the commit: the switch is for a commit"
for f in "$PRES" "$PLEDGE" "$AGENTS/$PRESERVE_AGENT.plist"; do
  [ -e "$f" ] || refuse "$f is not there: install the signed package of this commit first (doc/mvp-install.md, section 2)"
done
case "$("$PLEDGE" --version 2> /dev/null)" in
  *"built from $COMMIT12"*) ;;
  *) refuse "the installed package is not of this commit $COMMIT12: $("$PLEDGE" --version 2>&1 | head -n 1)" ;;
esac
[ -f "$SITE_JSON" ] || refuse "pledge keeps no backup target ($SITE_JSON is not there): the session's first part sets pledge up"
for member in user host port path; do
  site "$member" > /dev/null || refuse "pledge's copy of the target has no backup.$member"
done
[ -r "$PSTATE/repository-password" ] || refuse "preserve has no repository password of its own ($PSTATE/repository-password): the session's first backup makes it"

mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
RESUME=0
if [ -e "$STATE" ]; then
  RESUME=1
  RECORD=$(sed -n 's/^record=//p' "$STATE")
  [ -f "$RECORD" ] || refuse "$STATE names a record that is not there ($RECORD)"
  began=$(sed -n 's/^commit=//p' "$STATE")
  [ "$began" = "$HEAD_COMMIT" ] || refuse "an earlier run of this switch began at the commit $began and is not finished. In $ROOT: git checkout $began, then run this again."
else
  # The first backup's record of this commit: the session's own, found by what it says.
  FOUND=''
  for f in $(ls "$RECORDS"/first-backup-[0-9]*.log 2> /dev/null | sort -r); do
    [ "$(sed -n 's/^commit: //p' "$f" | tail -n 1)" = "$HEAD_COMMIT" ] || continue
    for p in first account refusals; do grep -qx "$p: as expected" "$f" || continue 2; done
    grep -q "^the site's path, read only with your own target: wrong-password$" "$f" || continue
    FOUND=$f
    break
  done
  [ -n "$FOUND" ] || refuse "no record of first-backup-run.sh shows, for the commit $COMMIT12, first, account and refusals as expected and the site's path answering wrong-password (preserve's password opening no key there yet). Run the session first: sh ci/hand-test/session.sh --rc 2"
  RECORD=$RECORDS/switch-$(date -u +%Y%m%dT%H%M%SZ).log
  [ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
  ( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
fi
WORK=$(mktemp -d "${tmp%/}/preserve-switch.XXXXXX") || refuse "cannot make a directory under ${tmp%/}"
exec 3< "$TTY" || refuse "cannot read $TTY"
# The run's own output: a signal can arrive while a command's redirection is in force, and the end is for the person.
exec 6>&1 7>&2

# -- saying, and judging -----------------------------------------------------------------------------------------------------------
note() { printf '%s\n' "$*" >> "$RECORD"; }
say() { note "$*"; printf '%s\n' "$*"; }
first_lines() { head -n 3 "$1" 2> /dev/null | tr '\n' ' '; }
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }
ANSWER=''
answer() {
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  note "answered: $ANSWER"
}
# pres NAME ARGUMENTS...: the installed preserve; RC, its output in $WORK/NAME.out and .err, both in the record.
pres() {
  name=$1
  shift
  note "+ preserve $*"
  limit 900 "$PRES" "$@" < /dev/null > "$WORK/$name.out" 2> "$WORK/$name.err"
  RC=$?
  note "exit $RC"
  for f in "$WORK/$name.out" "$WORK/$name.err"; do
    [ ! -s "$f" ] || sed 's/^/  | /' "$f" >> "$RECORD"
  done
}
did() { grep -qx "done $1" "$STATE" 2> /dev/null; }
mark() { printf 'done %s\n' "$1" >> "$STATE"; }
fact() { sed -n "s/^$1=//p" "$STATE" 2> /dev/null | tail -n 1; }

# -- the end -----------------------------------------------------------------------------------------------------------------------
AGENT_STOPPED=0 STOPPED=0 COMPLETE=0
STEPS="adopted dryrun ran started refused"
step_words() {
  case $1 in
    adopted) echo "step 4: preserve adopt site --retire (Atticus's password again)" ;;
    dryrun) echo "step 5: the dry run of the prune, judged by you" ;;
    ran) echo "step 6: preserve's first backup after the switch" ;;
    started) echo "step 6: preserve's launch agent started" ;;
    refused) echo "step 7: Atticus's refusal" ;;
  esac
}
finish() {
  exec 1>&6 2>&7
  trap '' HUP INT TERM
  trap - EXIT
  say ""
  code=1
  if [ "$COMPLETE" = 1 ]; then
    if did bad; then verdict=differs
    elif did miss; then verdict="not shown"
    else verdict="as expected"; code=0
    fi
    say "== result"
    say "$PROPERTY: $verdict"
    say "commit: $HEAD_COMMIT"
    rm -f "$STATE"
  elif ! did typed; then
    # Before the typed word nothing is changed at the provider and nothing of preserve's is left.
    if [ "$AGENT_STOPPED" = 1 ]; then
      if agent_up "$PRESERVE_AGENT" > "$WORK/up.out" 2>&1; then say "preserve's launch agent is started again."
      else say "preserve's launch agent did not start: launchctl bootstrap gui/$UID_NOW $AGENTS/$PRESERVE_AGENT.plist"
      fi
    fi
    say "Nothing was changed at the provider. If you switched Atticus's scheduled backups or its prune off for this, switch them on again in Atticus's settings."
    say "To try again: cd $ROOT && sh crates/p-reserve/mac/hand-test/switch-run.sh"
    rm -f "$STATE"
  else
    say "== the switch is not finished"
    say "done: $(grep '^done ' "$STATE" | sed 's/^done //' | tr '\n' ' ')"
    next=''
    for s in $STEPS; do if ! did "$s"; then next=$s; break; fi; done
    [ -z "$next" ] || say "next: $(step_words "$next")"
    say "From the typed word on nothing is put back. preserve's launch agent stays stopped until its start in step 6."
    say "To go on: cd $ROOT && sh crates/p-reserve/mac/hand-test/switch-run.sh"
  fi
  [ ! -d "$WORK" ] || rm -rf "${WORK:?}"
  say "the record: $RECORD"
  exit "$code"
}
stop() { say "STOP: $*"; STOPPED=1; finish; }
trap 'STOPPED=1; finish' EXIT
trap 'exec 1>&6 2>&7; say "INTERRUPTED"; STOPPED=1; finish' HUP INT TERM

# -- the record's head -------------------------------------------------------------------------------------------------------------
if [ "$RESUME" = 1 ]; then
  note ""
  note "resumed: $(date -u +%Y-%m-%dT%H:%M:%SZ), done: $(grep '^done ' "$STATE" | sed 's/^done //' | tr '\n' ' ')"
else
  note "hand check: $PROPERTY"
  note "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  note "commit: $HEAD_COMMIT"
  if command -v sw_vers > /dev/null 2>&1; then note "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"; fi
  note "uname: $(uname -srm)"
  [ "$ANY_OS" = 0 ] || note "NOT A MAC: --any-os was given; this record shows nothing of a Mac"
  note "the first backup's record this rests on: ${FOUND##*/}"
fi
REPOSITORY="$(site user)@$(site host):$(site port)/$(site path)"

# -- step 0: what the site's path says now --------------------------------------------------------------------------------------------
say ""
say "== the start"
say "The repository: $REPOSITORY"
pres look snapshots site --format json
if [ "$RC" = 0 ]; then look=ok
elif grep -q 'wrong-password' "$WORK/look.out" "$WORK/look.err"; then look=wrong-password
elif grep -q 'no-repository' "$WORK/look.out" "$WORK/look.err"; then look=no-repository
else look="not read (exit $RC)"
fi
say "preserve's own password at the site's path: $look"
case $look in
  wrong-password) ;;
  ok)
    # After the typed word an earlier run may have added preserve's key already.
    did typed || stop "preserve's password opens the repository already: it is switched, or preserve's own. There is nothing to adopt." ;;
  no-repository) stop "the site's path holds no repository: there is nothing to adopt, the first backup makes it." ;;
  *) stop "the site's path cannot be read ($(first_lines "$WORK/look.err")). Nothing was changed." ;;
esac

# -- step 1: preserve's launch agent ------------------------------------------------------------------------------------------------
cat > "$WORK/jobs.pl" <<'JOBS'
# jobs.pl SOCKET: how many jobs of preserve's daemon have not ended.
use strict; use warnings; use IO::Socket::UNIX; use JSON::PP;
$| = 1; alarm 8;
my $socket = IO::Socket::UNIX->new(Peer => $ARGV[0]) or do { print "0\n"; exit 0 };
$socket->autoflush(1);
my $json = JSON::PP->new->canonical;
print $socket $json->encode({ schema_version => 1, type => "hello", client => "switch-run" }), "\n";
my $line = <$socket>;
print $socket $json->encode({ schema_version => 1, type => "jobs", id => "1" }), "\n";
while (defined($line = <$socket>)) {
  my $m = eval { $json->decode($line) } or next;
  next unless ($m->{id} // "") eq "1";
  my $n = 0;
  for my $j (@{ $m->{result}{jobs} // [] }) { $n++ unless ($j->{state} // "") eq "finished" }
  print "$n\n"; exit 0;
}
print "0\n";
JOBS
# access.pl SOCKET: `file_access` of the daemon's status: granted, missing or unknown; absent where the status has none, no-answer
# where there is no status. A Mac's status asks pledge first, which may take its time: a minute, then it gives up.
cat > "$WORK/access.pl" <<'ACCESS'
use strict; use warnings; use IO::Socket::UNIX; use JSON::PP;
$| = 1; alarm 60;
my $socket = IO::Socket::UNIX->new(Peer => $ARGV[0]) or do { print "no-answer\n"; exit 0 };
$socket->autoflush(1);
my $json = JSON::PP->new->canonical;
print $socket $json->encode({ schema_version => 1, type => "hello", client => "switch-run" }), "\n";
my $line = <$socket>;
print $socket $json->encode({ schema_version => 1, type => "status", id => "1" }), "\n";
while (defined($line = <$socket>)) {
  my $m = eval { $json->decode($line) } or next;
  next unless ($m->{id} // "") eq "1";
  my $v = $m->{result}{file_access};
  print((defined $v && !ref $v && $v =~ /\A[a-z]+\z/) ? "$v\n" : "absent\n"); exit 0;
}
print "no-answer\n";
ACCESS
# -- the grant, before anything is changed: the first backup after the key is deleted must be able to read the home -------------
# Once Atticus's key is deleted, a preserve that may not read the home backs up nothing (no-file-access) and the gap grows. The
# package's removal in the session reset Full Disk Access; nothing grants it again but the person.
if ! did typed; then
  say ""
  say "== the grant: Full Disk Access"
  access=$(limit 75 perl "$WORK/access.pl" "$SOCKET" 2> /dev/null) || access=no-answer
  [ -n "$access" ] || access=no-answer
  say "preserve's daemon says file_access: $access"
  case $access in
    granted) ;;
    no-answer) stop "preserve's daemon does not answer on $SOCKET: install the package for keeps (doc/mvp-install.md, section 2) and wait until its launch agent runs, then run this again. Nothing was changed." ;;
    *) stop "preserve has no Full Disk Access (the daemon says $access): System Settings, Privacy and Security, Full Disk Access, add /usr/local/bin/preserve and switch it on (the session's removal of the package reset it). If it still says so after that, start the daemon again: launchctl kickstart -k gui/$UID_NOW/$PRESERVE_AGENT. Then run this again. Nothing was changed: without the grant the first backup after the switch would back up nothing." ;;
  esac
fi

if ! did started; then
  say ""
  say "== step 1: preserve's launch agent"
  open_jobs=$(limit 12 perl "$WORK/jobs.pl" "$SOCKET" 2> /dev/null) || open_jobs=0
  [ "$open_jobs" = 0 ] || stop "a backup or prune of preserve's daemon is running: wait until it has ended, then run this again. Nothing was changed."
  AGENT_STOPPED=1
  ! loaded "$PRESERVE_AGENT" || launchctl bootout "gui/$UID_NOW/$PRESERVE_AGENT" >> "$RECORD" 2>&1
  ! loaded "$PRESERVE_AGENT" || stop "preserve's launch agent does not stop"
  say "preserve's launch agent is stopped: no scheduled backup or prune starts until step 6."
fi

# -- steps 2 and 3, the provider's snapshot and the typed word: before the repository is changed ------------------------------------
# ask_yes NAME QUESTION: the person says y, or the script stops (still before the typed word).
ask_yes() {
  drop_typed
  say "$2"
  printf 'Type y, or anything else to stop, then return: '
  answer
  [ "$ANSWER" = y ] || stop "you did not say yes to: $1"
}
if ! did typed; then
  say ""
  say "== step 2: Atticus"
  say "Open Atticus's settings (its window, or its menu bar item)."
  say "Atticus may log in as the box's main account, not as $(site user): the main account sees the sub-account's directory under the sub-account's name, so the path Atticus shows can have that name in front of $(site path)."
  ask_yes "atticus_repository_is_the_sites" "Is the DIRECTORY Atticus backs up to the same one as named above ($REPOSITORY), with the login it has of its own (not preserve's key)? Answer y where it is that directory, whichever account's path it shows."
  ask_yes "atticus_schedule_and_prune_off" "Are Atticus's scheduled backups off and its own prune off, with Atticus itself left running (do not quit it, do not remove it)?"
  say "What launchd lists for Atticus on this Mac (you read it; only the schedule you switched off is to be quiet):"
  launchctl list 2> /dev/null | grep -i atticus | sed 's/^/  /' > "$WORK/atticus.list"
  if [ -s "$WORK/atticus.list" ]; then tee -a "$RECORD" < "$WORK/atticus.list"; else say "  (nothing named Atticus)"; fi
  ask_yes "atticus_last_backup_has_ended" "Has Atticus's last backup ended (nothing of it is running or about to start)?"

  say ""
  say "== step 3: no restic process"
  n=0
  while pgrep -x restic > /dev/null 2>&1; do
    [ "$n" -lt "$RESTIC_WAIT" ] || stop "a restic process still runs, after $RESTIC_WAIT seconds. Let Atticus's run end, then run this again."
    [ "$n" != 0 ] || say "a restic process runs (an Atticus backup): waiting up to $RESTIC_WAIT seconds for it to end"
    sleep "$POLL"
    n=$((n + POLL))
  done
  say "no restic process runs"

  say ""
  say "== the provider's snapshot and the typed word"
  say "From the typed word on this cannot be undone: preserve deletes the key Atticus opens the repository with. Atticus then"
  say "cannot back up, prune or read; its app stays installed and its login key stays. Browsing and restoring are preserve's."
  ask_yes "providers_snapshot_is_taken" "Have you taken a snapshot of the provider's box (in the provider's Console), after Atticus's last backup, and does it exist now?"
  drop_typed
  say "Type the word switch, then return, to delete Atticus's key. Anything else stops with nothing changed."
  printf '> '
  answer
  [ "$ANSWER" = switch ] || stop "the word was not typed"
  ( umask 077; { echo "commit=$HEAD_COMMIT"; echo "record=$RECORD"; } > "$STATE" ) || stop "cannot write $STATE"
  mark typed
  note "the typed word was given"
fi

# -- step 4: adopt ----------------------------------------------------------------------------------------------------------------------
# summary FILE: adopt's record as lines for the person and the record: ids only, no value of a key.
adopt_lines() {
  perl -MJSON::PP -e '
    open my $f, "<", $ARGV[0] or exit 1; local $/; my $d = JSON::PP->new->utf8->decode(scalar <$f>);
    my $k = $d->{keys}; my $n = $d->{newest};
    print "repository: $d->{repository}, format version $d->{version}\n";
    print "keys before: ", join(" ", @{ $k->{before} }), "\n";
    print "keys after: ", join(" ", @{ $k->{after} }), "\n";
    print "key added: ", $k->{added} // "none (preserve had its key)", "\n";
    print "key deleted: ", $k->{deleted} // "none", "\n";
    print "other keys: $k->{others}\n";
    print "snapshots: $d->{snapshots}\n";
    if ($n) {
      print "newest snapshot: $n->{time}, host $n->{host}, paths ", join(",", @{ $n->{paths} }), ", tags ", join(",", @{ $n->{tags} }), "\n";
      print "written by: ", (length $n->{program_version} ? $n->{program_version} : "(no program version recorded)"), "\n";
    }
    my $p = $d->{parent}; print "next backup of home finds a parent: ", ($p->{snapshot} // ($p->{asked} ? "none" : "not asked")), "\n"' "$1"
}
if ! did adopted; then
  say ""
  say "== step 4: preserve adopt site --retire"
  say "preserve asks for Atticus's repository password now, and for the device owner's yes. Type the password at preserve's prompt"
  say "(it is not shown); this script never sees it and the record never holds it."
  drop_typed
  note "+ preserve adopt site --retire --format json"
  # stdin is the terminal; preserve's words, the prompt among them, go to the screen alone; the record gets its exit code and
  # its record of ids (stdout), and of what it said only the outcome's name.
  ( limit 900 "$PRES" adopt site --retire --format json <&3 3<&- 2>&1 > "$WORK/adopt.out"; echo "$?" > "$WORK/adopt.rc" ) | tee "$WORK/adopt.err" > "$SHOWN"
  stty echo <&3 2> /dev/null || true
  RC=$(cat "$WORK/adopt.rc" 2> /dev/null) || RC=1
  note "exit $RC"
  if [ "$RC" != 0 ]; then
    for w in wrong-password no-repository not-run failed; do
      if grep -q "$w" "$WORK/adopt.out" "$WORK/adopt.err" 2> /dev/null; then note "outcome: $w"; outcome=$w; break; fi
    done
    case ${outcome:-} in
      wrong-password|no-repository|not-run) stop "preserve adopt ended with ${outcome:-} (exit $RC): nothing was changed. The typed word was given, so the switch is under way; run it again and type the password again." ;;
      *) stop "preserve adopt ended (exit $RC) and said what it did above: read it before you go on. Adopt is repeatable: running this again asks for the password again." ;;
    esac
  fi
  adopt_lines "$WORK/adopt.out" > "$WORK/adopt.lines" || stop "preserve adopt's record cannot be read"
  while IFS= read -r line; do say "  $line"; done < "$WORK/adopt.lines"
  [ "$(json "$WORK/adopt.out" retire)" = true ] || stop "adopt's record does not say --retire"
  if [ "$(json "$WORK/adopt.out" keys.deleted)" = "" ] && [ "$(json "$WORK/adopt.out" keys.old)" != "$(json "$WORK/adopt.out" keys.own)" ]; then
    stop "adopt ended 0 but deleted no key: Atticus may still open the repository. Read what it said above."
  fi
  SNAPSHOTS=$(json "$WORK/adopt.out" snapshots) || stop "adopt's record has no snapshot count"
  PARENT=$(json "$WORK/adopt.out" parent.snapshot) || PARENT=none
  VERSION=$(json "$WORK/adopt.out" newest.program_version) || VERSION=''
  { echo "snapshots=$SNAPSHOTS"; echo "parent=$PARENT"; } >> "$STATE"
  mark adopted
  # The facts of the record's table that only the person knows, where adopt does not say them.
  if [ -z "$VERSION" ]; then
    drop_typed
    say "Atticus's newest snapshot records no program version: an older restic than 0.17. Which version is in Atticus's app bundle?"
    printf 'Type it (for example 0.16.4), or unknown, then return: '
    answer
    case "$ANSWER" in unknown) mark miss ;; esac
  fi
  # preserve lists what Atticus wrote.
  pres after snapshots site --format json
  listed=$(grep -o '"id"' "$WORK/after.out" | wc -l | tr -d ' ')
  if [ "$RC" = 0 ] && [ "$listed" = "$SNAPSHOTS" ]; then say "ok        preserve's password alone lists the $listed snapshots Atticus wrote"
  else say "DIFFERS   preserve lists $listed snapshots after the switch, adopt counted $SNAPSHOTS (exit $RC)"; mark bad
  fi
  perl -MJSON::PP -e '
    open my $f, "<", $ARGV[0] or exit 1; local $/; my $d = JSON::PP->new->utf8->decode(scalar <$f>); my %g;
    $g{ $_->{host} . " " . join(",", @{ $_->{paths} }) }++ for @{ $d->{snapshots} };
    print "  group: $_ ($g{$_})\n" for sort keys %g' "$WORK/after.out" 2> /dev/null | tee -a "$RECORD"
else
  SNAPSHOTS=$(fact snapshots)
  PARENT=$(fact parent)
fi

# -- step 5: the dry run ------------------------------------------------------------------------------------------------------------
if ! did dryrun; then
  say ""
  say "== step 5: what preserve's first prune would forget (a dry run: nothing is forgotten)"
  pres dry prune site --dry-run --format json
  [ "$RC" = 0 ] || stop "preserve prune --dry-run ended with exit $RC: $(first_lines "$WORK/dry.err")"
  pres groups snapshots site --format json
  [ "$RC" = 0 ] || stop "preserve snapshots ended with exit $RC: $(first_lines "$WORK/groups.err")"
  perl -MJSON::PP -e '
    sub slurp { open my $f, "<", $_[0] or exit 1; local $/; JSON::PP->new->utf8->decode(scalar <$f>) }
    my ($p, $s) = (slurp($ARGV[0]), slurp($ARGV[1]));
    my %forget = map { $_ => 1 } @{ $p->{forgotten} }; my %g;
    sub day { my @t = gmtime $_[0]; sprintf "%04d-%02d-%02d", $t[5] + 1900, $t[4] + 1, $t[3] }
    for my $x (@{ $s->{snapshots} }) {
      my $g = $g{ $x->{host} . " " . join(",", @{ $x->{paths} }) } //= { total => 0, forget => [] };
      $g->{total}++; push @{ $g->{forget} }, $x->{time} if $forget{ $x->{id} };
    }
    for my $k (sort keys %g) {
      my $g = $g{$k}; my @f = sort { $a <=> $b } @{ $g->{forget} };
      printf "  %s: %d snapshots, would forget %d, keep %d%s\n", $k, $g->{total}, scalar @f, $g->{total} - @f,
        @f ? sprintf(" (forgotten ones from %s to %s)", day($f[0]), day($f[-1])) : "";
    }
    printf "  in all: would forget %d, keep %d, %d bytes reclaimable\n", scalar @{ $p->{forgotten} }, $p->{kept}, $p->{reclaimable_bytes} // 0' \
    "$WORK/dry.out" "$WORK/groups.out" > "$WORK/dry.lines" || stop "the dry run's record cannot be read"
  while IFS= read -r line; do say "$line"; done < "$WORK/dry.lines"
  say "The newest snapshot of each group is always kept. preserve's first scheduled prune forgets exactly these, by the retention"
  say "of the site's bundle, else of $CONFIG, else the preset Standard (48 hourly, 14 daily, 12 weekly, every monthly)."
  drop_typed
  say "Is that list what you want forgotten? Type go to continue, anything else to stop and keep more first."
  printf '> '
  answer
  if [ "$ANSWER" != go ]; then
    say "To keep more: put these lines into $CONFIG (make the file where it is not there; a file with only this table changes nothing else), with the numbers you want, and run this again. The adoption is done and is not asked for again."
    say "[site.retention]"
    say "keep_hourly = 48"
    say "keep_daily = 14"
    say "keep_weekly = 12"
    say "keep_monthly = \"unlimited\""
    stop "you did not say go: preserve's launch agent stays stopped, nothing is forgotten."
  fi
  mark dryrun
fi

# -- step 6: the first backup, and the agent ----------------------------------------------------------------------------------------
if ! did ran; then
  say ""
  say "== step 6: preserve's first backup after the switch"
  say "Where the parent is found it reads little; otherwise it reads the whole home, which takes minutes to hours."
  began=$(date -u +%s)
  note "+ preserve run --format json (up to $RUN_LIMIT seconds)"
  limit "$RUN_LIMIT" "$PRES" run --format json < /dev/null > "$WORK/run.out" 2> "$WORK/run.err"
  RC=$?
  note "exit $RC"
  for f in "$WORK/run.out" "$WORK/run.err"; do [ ! -s "$f" ] || sed 's/^/  | /' "$f" >> "$RECORD"; done
  took=$(($(date -u +%s) - began))
  outcome=$(json "$WORK/run.out" outcome) || outcome="no record (exit $RC)"
  added=$(json "$WORK/run.out" pairs.0.added_bytes) || added=unknown
  case "$PARENT" in none|"") with="no parent was found: the whole home was read" ;; *) with="the parent was snapshot $PARENT" ;; esac
  say "the run: outcome $outcome, $took seconds, $added bytes added; $with"
  echo "added=$added" >> "$STATE"
  if [ "$RC" != 0 ] || [ "$outcome" != ok ]; then
    say "NOT SHOWN the first run did not end ok ($outcome): read what preserve said above (Full Disk Access is the usual cause); the daemon's next scheduled backup is the first one then."
    mark miss
  fi
  mark ran
fi
if ! did started; then
  if agent_up "$PRESERVE_AGENT" >> "$RECORD" 2>&1; then say "preserve's launch agent is started: the schedule is preserve's alone now."
  else say "NOT STARTED preserve's launch agent did not start: launchctl bootstrap gui/$UID_NOW $AGENTS/$PRESERVE_AGENT.plist"; mark miss
  fi
  AGENT_STOPPED=0
  mark started
fi

# -- step 7: Atticus's refusal -------------------------------------------------------------------------------------------------------
if ! did refused; then
  say ""
  say "== step 7: Atticus's next start"
  say "In Atticus: back up now (do not switch its schedule on). It must end with its repository refusing the password."
  drop_typed
  say "Did Atticus's backup end with the repository refusing its password (a wrong or unknown password), and nothing was written?"
  printf 'Type y, or what you saw instead, or unknown, then return: '
  answer
  case "$ANSWER" in
    y) say "ok        Atticus's repository refuses its password" ;;
    unknown) say "NOT SHOWN Atticus's refusal: you do not know"; mark miss ;;
    *) say "DIFFERS   Atticus's next start: you saw: $ANSWER"; mark bad ;;
  esac
  drop_typed
  say "preserve's first run added $(fact added) bytes. Is that no more than what changed since Atticus's last snapshot?"
  printf 'Type y, or what you think instead, or unknown, then return: '
  answer
  case "$ANSWER" in
    y) say "ok        the first run added no more than what changed" ;;
    unknown) say "NOT SHOWN what the first run added: you do not know"; mark miss ;;
    *) say "DIFFERS   the first run added: $(fact added) bytes, you said: $ANSWER"; mark bad ;;
  esac
  mark refused
fi
say ""
say "Not shown by this record: macOS metadata of a restored file (the SPEC's open row). Before a restore is relied on, restore a file of a home with extended attributes with preserve and compare with xattr -l."
COMPLETE=1
finish
