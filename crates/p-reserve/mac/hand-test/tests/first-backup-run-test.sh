#!/bin/sh
# first-backup-run.sh against stand-ins for preserve, pledge and the tools of macOS. It runs on Linux and shows nothing of
# a Mac: the stand-ins do not model preserve or pledge, so what the script judges here means nothing. It shows that the
# script runs through every property without a shell error, and five things it must hold whatever happens:
#   - the repository password it has preserve show reaches the terminal and no file, and where preserve's app shows it,
#     what the app put on the clipboard reaches none either;
#   - preserve's app it opened is ended, and the file restored with it is gone, however the run ends; a password made
#     before is not said to have been shown;
#   - what it moved aside is back after a run, and after --undo of a killed run;
#   - it prunes nothing where the repository holds a backup that is not its own;
#   - it writes nothing at the site's path, where the site's path holds backups the test did not make, and stops where the test
#     path holds some (hand_session_writes_nothing_at_the_sites_path);
#   - the copy it signed under preserve's identifier is gone however the run ends
#     (hand_copy_under_preserves_identifier_is_removed_at_every_end).
#   sh crates/p-reserve/mac/hand-test/tests/first-backup-run-test.sh
# FIRST_TEST_SH names another shell to run the script with (`bash --posix` is nearer to the sh of a Mac).
set -u
LC_ALL=C
export LC_ALL
unset CDPATH SSH_CONNECTION SSH_TTY

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
SHELL_UNDER_TEST=${FIRST_TEST_SH:-sh}
# The hang guard, in seconds: the one ceiling on a wait for what a stand-in or the script does. It only turns a wait that
# would never end into a failure.
HANG_GUARD=120
export HANG_GUARD
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d /tmp/first-backup-test.XXXXXX) || exit 2
DAEMON=''
export SHELL_UNDER_TEST
trap '[ -z "$DAEMON" ] || kill "$DAEMON" 2> /dev/null; pkill -f "${T:?}/sys/Applications/preserve.app" 2> /dev/null; pkill -f "${T:?}/sys/Applications/pledge.app" 2> /dev/null; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

REPO=$T/repo STUBS=$T/stubs SYS=$T/sys
export HOME=$T/home TMPDIR=$T/tmp T CALLS=$T/calls
PSTATE="$HOME/Library/Application Support/p-reserve"
SITE="$HOME/Library/Application Support/pledge/backup/site.json"
RECORDS=$HOME/procession-archives/hand-checks
SECRET=PASSWORD-OF-THE-TEST-7f3a
export SECRET

mkdir -p "$REPO/crates/p-reserve/mac/hand-test" "$REPO/crates/p-ledge/mac/hand-test" "$STUBS" "$SYS/usr/local/bin" \
  "$SYS/Library/LaunchAgents" "$TMPDIR" "$T/darwin" "$PSTATE" "$(dirname "$SITE")" || exit 2
cp "$HERE/../first-backup-run.sh" "$REPO/crates/p-reserve/mac/hand-test/"
cp "$ROOT/crates/p-ledge/mac/hand-test/found.sh" "$REPO/crates/p-ledge/mac/hand-test/"
git -C "$REPO" init -q && git -C "$REPO" add -A && git -C "$REPO" -c user.name=t -c user.email=t@invalid commit -qm one || exit 2
export COMMIT12="$(git -C "$REPO" rev-parse --short=12 HEAD)"
: > "$SYS/Library/LaunchAgents/de.c-it-work.procession.pledge.serve.plist"
: > "$SYS/Library/LaunchAgents/de.c-it-work.procession.preserve.serve.plist"

stub() { cat > "$1" && chmod 755 "$1"; }
stub "$SYS/usr/local/bin/preserve" <<'STUB'
#!/bin/sh
[ "${1:-}" != --version ] || { echo "preserve 0.0.0"; exit 0; }
state="$HOME/Library/Application Support/p-reserve"
config=$state/p-reserve.toml
echo "preserve $*" >> "$CALLS"
# At every call, while the run's own files are still there: is the password in one of them?
! grep -rq "$SECRET" "$HOME" "$TMPDIR" 2> /dev/null || : > "$T/leaked"
if [ -f "$T/kill-at" ] && [ "$(cat "$T/kill-at")" = "$1" ]; then rm "$T/kill-at"; kill -KILL "$PPID"; exit 9; fi
# With "$T/app-signal", that signal reaches the script as it asks for the snapshots with the app open and noted: only
# what it noted is ended when it is interrupted. The script waits for this answer, so the signal comes at this place.
if [ "$1" = snapshots ] && [ -e "$T/app-signal" ] && grep -q "/preserve-app\$" "$HOME/procession-archives/hand-checks/first-backup.state/pids" 2> /dev/null; then
  signal=$(cat "$T/app-signal")
  rm "$T/app-signal"
  # The script's shell alone, the oldest ancestor of this stand-in with the script's command line: a signal to its group
  # would end the app too, and show nothing. Not by pkill: a Mac's pkill leaves out the processes it descends from, and the
  # script's shell is one of them, so there it signals nothing.
  target=''
  p=$PPID
  while [ -n "$p" ] && [ "$p" -gt 1 ]; do
    case "$(ps -ww -p "$p" -o command= 2> /dev/null)" in
      "$SHELL_UNDER_TEST $T/repo/crates/p-reserve/mac/hand-test/first-backup-run.sh"*) target=$p ;;
    esac
    p=$(ps -o ppid= -p "$p" 2> /dev/null | tr -d ' ')
  done
  [ -z "$target" ] || kill -"$signal" "$target"
fi
# Each path of the site's target is a repository of its own: $T/repos/<path>, with its snapshots and their copies. Every call that
# writes names the path in $T/writes, for the test to look at.
path=$(sed 's/.*"path":"\([^"]*\)".*/\1/' "$HOME/Library/Application Support/pledge/backup/site.json")
repo=$T/repos/$(printf '%s' "$path" | tr / _)
case "$1" in
  catalog) exit 0 ;;
  target-from-site)
    : > "$state/repository-password"
    echo "The repository password of this Mac's backup, shown this once: $SECRET" ;;
  reprovision)
    echo "$path" >> "$T/writes"
    if [ -d "$repo" ]; then echo '{"type":"reprovision","repository":"exists"}'
    else mkdir -p "$repo/snaps" && : > "$repo/snapshots" && echo '{"type":"reprovision","repository":"initialised"}'
    fi ;;
  health)
    if grep -q '^\[\[target\]\]' "$config" 2> /dev/null; then echo "a target comes from the site" >&2; exit 3; fi
    if grep -q '^\[source.dump\]' "$config" 2> /dev/null; then echo "a source is a snapshot" >&2; exit 3; fi
    # what the engine's summary says of the test's directory: nothing where a file of excludes leaves everything out
    src=$HOME/preserve-hand-test-source
    if [ -e "$HOME/.backup_excludes" ]; then
      echo '{"pairs":[{"source":"home","target":"site","last_snapshot":{"files":0,"bytes":0},"reasons":["empty-snapshot"]}]}'; exit 1
    fi
    printf '{"pairs":[{"source":"home","target":"site","last_snapshot":{"files":%s,"bytes":%s}}]}\n' \
      "$(find "$src" -type f | wc -l | tr -d ' ')" "$(find "$src" -type f -exec cat {} + | wc -c | tr -d ' ')" ;;
  run)
    ! grep -qE '^\[\[target\]\]|^\[source.dump\]' "$config" 2> /dev/null || exit 3
    [ -d "$repo" ] || { echo "no-repository" >&2; exit 3; }
    echo "$path" >> "$T/writes"
    n=$(($(cat "$T/count" 2> /dev/null || echo 0) + 1)); echo "$n" > "$T/count"
    id=$(printf '%064d' "$n")
    cp -Rp "$HOME/preserve-hand-test-source" "$repo/snaps/$id"
    echo "$id $HOME/preserve-hand-test-source" >> "$repo/snapshots"
    printf '{"type":"run","outcome":"ok","pairs":[{"snapshot":"%s","read":"snapshot","outcome":"ok"}]}\n' "$id" ;;
  snapshots)
    [ -d "$repo" ] || { echo "no-repository" >&2; exit 3; }
    printf '{"type":"snapshots","snapshots":['
    awk '{ printf "%s{\"id\":\"%s\",\"paths\":[\"%s\"]}", (NR > 1 ? "," : ""), $1, $2 }' "$repo/snapshots" 2> /dev/null
    echo ']}' ;;
  restore)
    id=$3
    [ "$id" != latest ] || id=$(tail -n 1 "$repo/snapshots" | cut -d ' ' -f 1)
    rel=${4#"$HOME/preserve-hand-test-source"}
    cp -Rp "$repo/snaps/$id$rel" "$6" ;;
  prune)
    echo "$path" >> "$T/writes"
    n=$(wc -l < "$repo/snapshots")
    ids=$(awk -v n=$((n)) 'NR < n { printf "%s\"%s\"", (NR > 1 ? "," : ""), $1 }' "$repo/snapshots")
    tail -n 1 "$repo/snapshots" > "$repo/snapshots.new" && mv "$repo/snapshots.new" "$repo/snapshots"
    printf '{"type":"prune","forgotten":[%s]}\n' "$ids" ;;
esac
STUB
stub "$SYS/usr/local/bin/pledge" <<'STUB'
#!/bin/sh
case "$1" in
  --version) echo "pledge 0.0.0 (release release-test, built from $COMMIT12)" ;;
  status) echo "person: noa" ;;
  keys) echo "bound   SHA256:abc  ecdsa-sha2-nistp256 AAAA" ;;
  history) echo "x signing-request refused (only-over-bound-key-service)" ;;
  serve) echo "does not serve" >&2; exit 1 ;;
esac
STUB
stub "$STUBS/cargo" <<'STUB'
#!/bin/sh
while [ "$#" -gt 0 ]; do [ "$1" != --target-dir ] || target=$2; shift; done
mkdir -p "$target/debug/examples"
cp "$T/stubs/probe" "$target/debug/examples/mac-probe"
printf '#!/bin/sh\necho "preserve: no team signed this preserve" >&2\n' > "$target/debug/preserve"
chmod 755 "$target/debug/preserve"
STUB
stub "$STUBS/probe" <<'STUB'
#!/bin/sh
case "$1" in
  ask-target) echo "not answered: Invalid"; exit 3 ;;
  list)
    # "$T/signal" is sent to the script under test while this copy is there, and to the copy as a terminal would.
    if [ -e "$T/signal" ]; then
      ls "${0%/*}" > "$T/copies-then"
      kill -"$(cat "$T/signal")" "$PPID"
      kill -"$(cat "$T/signal")" $$
    fi
    shift 6
    echo "logged in"
    for dir in "$@"; do
      echo "dir \"$dir\" is \"/x\""
      case "$dir" in
        .zfs/snapshot) echo '  "daily-1"' ;;
        .zfs/snapshot/daily-1/*)
          sed -n 's/^snapshot=\(.*\)/  "\1"/p' "$HOME/procession-archives/hand-checks/first-backup.candidate" ;;
      esac
    done ;;
esac
STUB
stub "$STUBS/launchctl" <<'STUB'
#!/bin/sh
echo "launchctl $*" >> "$CALLS"
mkdir -p "$T/loaded"
case "$1" in
  print) [ -e "$T/loaded/${2##*/}" ] ;;
  bootstrap) name=${3##*/}; name=${name%.plist}; [ "$name" != impostor ] || name=de.c-it-work.procession.preserve.hand-test.impostor; : > "$T/loaded/$name" ;;
  bootout) rm -f "$T/loaded/${2##*/}" ;;
esac
STUB
# codesign: with "$T/sign-fails" the copy under preserve's identifier is signed and codesign then fails.
stub "$STUBS/codesign" <<'STUB'
#!/bin/sh
for file; do :; done
if [ "$1" = --display ]; then echo "CodeDirectory flags=0x10000(runtime)" >&2
elif [ -e "$T/sign-fails" ]; then
  case $file in */probe-preserve) ls "${file%/*}" > "$T/copies-then"; exit 1 ;; esac
fi
STUB
for tool in security tmutil sw_vers nc ssh; do printf '#!/bin/sh\nexit 0\n' > "$STUBS/$tool"; done
# preserve's app as installed. It makes the password where there is none, as the person's press would, and with
# "$T/app-restores" writes the file a restore would; then it says that it has done both, and stays.
mkdir -p "$SYS/Applications/preserve.app/Contents/MacOS"
stub "$SYS/Applications/preserve.app/Contents/MacOS/preserve-app" <<'STUB'
#!/bin/sh
state="$HOME/Library/Application Support/p-reserve"
[ -e "$state/repository-password" ] || : > "$state/repository-password"
if [ -e "$T/app-restores" ]; then
  # whole, or not there
  cp "$HOME/preserve-hand-test-source/keep.txt" "$HOME/preserve-app-restored.part"
  mv "$HOME/preserve-app-restored.part" "$HOME/preserve-app-restored.txt"
fi
: > "$T/app-ready.$$"
# Until the test is over and its directory gone: it ends by no time of its own.
while [ -d "$T" ]; do sleep 1; done
STUB
# pledge's app, which only the login item's steps open: it does nothing but be there.
mkdir -p "$SYS/Applications/pledge.app/Contents/MacOS"
stub "$SYS/Applications/pledge.app/Contents/MacOS/pledge-app" <<'STUB'
#!/bin/sh
: > "$T/app-ready.$$"
while [ -d "$T" ]; do sleep 1; done
STUB
stub "$STUBS/open" <<'STUB'
#!/bin/sh
echo "open $*" >> "$CALLS"
case "$2" in
  *pledge.app) "$2/Contents/MacOS/pledge-app" < /dev/null > /dev/null 2>&1 & ;;
  *) "$2/Contents/MacOS/preserve-app" < /dev/null > /dev/null 2>&1 & ;;
esac
# Back once the app has done what it does at its start: the script looks for it right after.
app=$!
n=0
until [ -e "$T/app-ready.$app" ]; do
  kill -0 "$app" 2> /dev/null || { echo "the app ended at its start" >&2; exit 1; }
  [ "$n" -lt $((10 * HANG_GUARD)) ] || { echo "the app never did what it does at its start" >&2; exit 1; }
  sleep 0.1; n=$((n + 1))
done
STUB
# The clipboard: after the script's marker, the first look finds what the app copied, the next finds it taken off.
stub "$STUBS/pbcopy" <<'STUB'
#!/bin/sh
cat > /dev/null
echo 0 > "$T/looks"
STUB
stub "$STUBS/pbpaste" <<'STUB'
#!/bin/sh
n=$(($(cat "$T/looks" 2> /dev/null || echo 0) + 1)); echo "$n" > "$T/looks"
[ "$n" != 1 ] || printf '%-43.43s' "$SECRET"
STUB
printf '#!/bin/sh\necho "$T/darwin/"\n' > "$STUBS/getconf"
printf '#!/bin/sh\necho "Now drawing from AC Power"; echo " -InternalBattery-0 100%%"\n' > "$STUBS/pmset"
printf '#!/bin/sh\necho "Network information"\n' > "$STUBS/scutil"
printf '#!/bin/sh\necho "    \\"HIDIdleTime\\" = 1"\n' > "$STUBS/ioreg"
chmod 755 "$STUBS"/*

# A daemon that answers on preserve's socket so that the script goes on; what it answers means nothing.
cat > "$T/daemon.pl" <<'DAEMON'
use strict; use warnings; use IO::Socket::UNIX; use JSON::PP;
$SIG{CHLD} = "IGNORE"; $SIG{PIPE} = "IGNORE"; alarm 10 * $ENV{HANG_GUARD};
my ($path, $config) = @ARGV;
my $server = IO::Socket::UNIX->new(Local => $path, Listen => 8) or die "$!\n";
$| = 1; print "listening\n";
my $json = JSON::PP->new->canonical;
while (my $c = $server->accept) {
  if (open my $f, "<", $config) { local $/; my $text = <$f>; if ($text =~ /^\[\[target\]\]|^\[source\.dump\]/m) { close $c; next } }
  $c->autoflush(1);
  while (my $line = <$c>) {
    my $m = $json->decode($line);
    if ($m->{type} eq "hello") { print $c $json->encode({ type => "hello" }), "\n" }
    elsif ($m->{type} eq "status") { print $c $json->encode({ type => "answer", id => $m->{id}, result => { schedule => {
      pairs => [ { state => "deferred", holds => [ "on-battery", "offline", "not-idle" ] } ] } } }), "\n" }
    elsif ($m->{type} eq "subscribe" && $m->{topics}[0] eq "questions") { last }
    else { print $c $json->encode({ type => "error", id => $m->{id}, code => "refused", reason => "declined" }), "\n" }
  }
  close $c;
}
DAEMON
perl "$T/daemon.pl" "$PSTATE/p-reserve.sock" "$PSTATE/p-reserve.toml" > "$T/daemon.log" 2>&1 &
DAEMON=$!
n=0
until grep -qx listening "$T/daemon.log" 2> /dev/null; do
  kill -0 "$DAEMON" 2> /dev/null && [ "$n" -lt $((10 * HANG_GUARD)) ] || { echo "STOP: the stand-in daemon does not listen" >&2; cat "$T/daemon.log" >&2; exit 2; }
  sleep 0.1; n=$((n + 1))
done

seed() {
  rm -rf "${RECORDS:?}" "${T:?}/repos" "${T:?}/loaded" "${T:?}/count" "${T:?}/kill-at" "${T:?}/leaked" "${T:?}/writes"
  # Preserve's launch agent as it runs on the person's Mac, and the person's own repository at the site's path, with backups
  # this test did not make.
  mkdir -p "$T/loaded" "$T/repos/repo/snaps"
  : > "$T/loaded/de.c-it-work.procession.preserve.serve"
  printf '%064d /Users/noa/Documents\n' 7 > "$T/repos/repo/snapshots"
  cp "$T/repos/repo/snapshots" "$T/site-repo.was"
  : > "$T/writes"
  rm -f "$PSTATE/repository-password" "$PSTATE/ledger.prom"
  echo "# the person's own configuration" > "$PSTATE/p-reserve.toml"
  printf '{"v":1,"site":"lab","person":"noa","backup":{"host":"backup.invalid","port":23,"user":"u1","path":"repo","host_key":"ssh-ed25519 AAAA","fresh_within_hours":24,"stale_after_hours":48}}\n' > "$SITE"
  cp "$PSTATE/p-reserve.toml" "$T/config.was"
  cp "$SITE" "$T/site.was"
  : > "$CALLS"
  yes y | head -n 200 > "$T/answers"
  : > "$T/shown"
}
# script ARGUMENTS...: the script under test, with limits so that a broken variant cannot run on.
# COLUMNS=40: a terminal that is narrower than the paths of this test's stand-ins, as the Mac's ps takes it from the terminal it
# is run in; a ps that cuts a command line at that width (`ps -p PID -o command=`, no -ww) finds nothing of a long path.
script() {
  ( ulimit -t 120; ulimit -f 40000
    export PATH="$STUBS:$PATH" FIRST_ROOT="$SYS" FIRST_TTY="$T/answers" FIRST_SHOWN="$T/shown" HOLD_WAIT=1 IDLE_WAIT=0 REFUSED_WAIT=0 BIG_MIB=1 APP_WAIT=2 LOCK_WAIT=0 COLUMNS=40
    time_limit "$HANG_GUARD" $SHELL_UNDER_TEST "$REPO/crates/p-reserve/mac/hand-test/first-backup-run.sh" "$@" > "$T/out" 2>&1 )
}
of_mine() { script --any-os --team ABCDE12345 --identity 0000000000000000000000000000000000000000 --target-dir "$T/target" "$@"; }
record() { ls "$RECORDS"/first-backup-*.log | tail -n 1; }
as_before() {
  cmp -s "$PSTATE/p-reserve.toml" "$T/config.was" && cmp -s "$SITE" "$T/site.was" && [ ! -e "$PSTATE/ledger.prom" ] \
    && [ ! -e "$RECORDS/first-backup.state" ] && [ ! -e "$HOME/preserve-hand-test-source" ] \
    && [ ! -e "$TMPDIR/preserve-first-backup-hand-test" ] && [ ! -e "$HOME/.backup_excludes" ] && [ ! -e "$PSTATE/choices.json" ]
}

echo "-- every property"
seed
of_mine
RC=$?
check "the run ends by itself, with a verdict (exit 0 or 1)" '[ "$RC" = 0 ] || [ "$RC" = 1 ]'
check "no shell error and no break-off" '! grep -Eq "parameter not set|unbound variable|[Ss]yntax error|: not found|command not found|bad substitution|broke off|STOP:" "$T/out"'
for p in appsetup first asks schedule account pruned app appaccess appcounts appsettings notify loginitem refusals relay xpctarget form; do
  check "the record has a verdict for $p" 'grep -Eq "^$p: (as expected|differs|not shown)$" "$(record)"'
done
check "the record names the commit as the session reads it" 'grep -q "^HEAD: $(git -C "$REPO" rev-parse HEAD)$" "$(record)"'
no_password_written() { [ ! -e "$T/leaked" ] && ! grep -rq "$SECRET" "$HOME" "$TMPDIR" "$T/out" "$T/target" "$T/darwin" "$CALLS"; }
# A kill is not waited for: an app that was ended may take a moment to be gone.
no_app() {
  gone=0
  while pgrep -f "$SYS/Applications/preserve.app/Contents/MacOS/preserve-app" > /dev/null 2>&1; do
    [ "$gone" -lt $((10 * HANG_GUARD)) ] || return 1
    sleep 0.1; gone=$((gone + 1))
  done
}
check "with preserve's app wanted, the app makes the password and preserve is not asked to show it" \
  'grep -q "^ok        setup_shows_no_key_line_and_the_password_once: preserve made the password" "$(record)" && ! grep -q "^preserve target-from-site" "$CALLS"'
check "the password is in no file of the run, nor in its output" 'no_password_written'
check "what the run moved aside is back" 'as_before'
check "preserve's app is ended" 'no_app'
# The site's path holds backups this test did not make (seed): the whole run, every property, reaches it with no write.
NAME=hand_session_writes_nothing_at_the_sites_path
check "$NAME: no write reached the site's path, whose backups are as they were" \
  '[ -s "$T/writes" ] && ! grep -qx repo "$T/writes" && grep -qx repo-hand-test "$T/writes" && cmp -s "$T/repos/repo/snapshots" "$T/site-repo.was" && [ -z "$(ls -A "$T/repos/repo/snaps")" ]'
check "$NAME: the person's own target is back, and preserve's launch agent runs again" \
  'cmp -s "$SITE" "$T/site.was" && [ -e "$T/loaded/de.c-it-work.procession.preserve.serve" ]'

echo "-- without preserve's app"
seed
of_mine --only first
check "preserve showed the password on the terminal" 'grep -q "$SECRET" "$T/shown"'
check "the password is in no file of the run, nor in its output" 'no_password_written'

echo "-- preserve's app"
seed
: > "$PSTATE/repository-password"
of_mine --only appsetup
check "a password made before: appsetup is not shown, and not said to have been" \
  'grep -q "^appsetup: not shown$" "$(record)" && ! grep -q "the password once: preserve made\|Copy put the password" "$(record)"'
seed
: > "$T/app-restores"
of_mine --only app
rm "$T/app-restores"
check "the restore from the app is compared and the file removed" \
  'grep -q "^ok        and it is equal to the source" "$(record)" && [ ! -e "$HOME/preserve-app-restored.txt" ] && no_app && as_before'
seed
echo mine > "$HOME/preserve-app-restored.txt"
of_mine --only app
check "a file of that name that was there is refused and stays" \
  'grep -q "preserve-app-restored.txt is there" "$T/out" && [ "$(cat "$HOME/preserve-app-restored.txt")" = mine ]'
rm "$HOME/preserve-app-restored.txt"
# The signal comes with the app open.
seed
echo TERM > "$T/app-signal"
of_mine --only app
rm "$T/app-signal"
check "interrupted with the app open: the app is ended and everything is back" \
  'grep -q "^INTERRUPTED$" "$T/out" && no_app && as_before'
seed
mkdir -p "$RECORDS/first-backup.state"
: > "$RECORDS/first-backup.state/access-off"
: > "$RECORDS/first-backup.state/app-restore"
echo restored > "$HOME/preserve-app-restored.txt"
script --undo
check "--undo after a kill removes the restored file and says that Full Disk Access may be off" \
  '[ ! -e "$HOME/preserve-app-restored.txt" ] && grep -q "Full Disk Access of /usr/local/bin/preserve may still be off" "$T/out" && as_before'

echo "-- a run that is killed"
seed
echo prune > "$T/kill-at"
printf 'repository=u1@backup.invalid:23/repo-hand-test\nsnapshot=%064d\nsha=x\nsource=%s\n' 99 "$HOME/preserve-hand-test-source" > "$T/candidate"
mkdir -p "$RECORDS" && cp "$T/candidate" "$RECORDS/first-backup.candidate"
of_mine --only pruned
check "the run was killed at the prune, with preserve's configuration replaced" \
  '[ ! -e "$T/kill-at" ] && ! cmp -s "$PSTATE/p-reserve.toml" "$T/config.was"'
of_mine --only first
check "another run is refused while it is not undone" 'grep -q "an earlier run left something" "$T/out"'
script --undo
check "--undo ends 0" '[ "$?" = 0 ]'
check "--undo puts back what the killed run moved aside" 'as_before'

echo "-- the prune"
# The test repository as an earlier run left it: one backup of the test's own, noted for the provider's snapshots.
candidate() {
  mkdir -p "$RECORDS" "$T/repos/repo-hand-test/snaps/$(printf '%064d' 99)"
  printf 'repository=u1@backup.invalid:23/repo-hand-test\nsnapshot=%064d\nsha=x\nsource=%s\n' 99 "$HOME/preserve-hand-test-source" > "$RECORDS/first-backup.candidate"
  printf '%064d %s\n' 99 "$HOME/preserve-hand-test-source" > "$T/repos/repo-hand-test/snapshots"
}
seed
candidate
of_mine --only pruned
check "with only its own backups the script prunes (so that the next check means something)" 'grep -q "^preserve prune site" "$CALLS"'
seed
candidate
printf '%064d /Users/noa/Documents\n' 98 >> "$T/repos/repo-hand-test/snapshots"
of_mine --only pruned
check "with a backup that is not its own it prunes nothing" '! grep -q "^preserve prune" "$CALLS"'
check "and says the property is not shown" 'grep -q "^pruned: not shown$" "$(record)"'

echo "-- the test path holds a backup that is not the test's"
seed
mkdir -p "$T/repos/repo-hand-test/snaps"
printf '%064d /Users/noa/Documents\n' 5 > "$T/repos/repo-hand-test/snapshots"
of_mine --only first
RC=$?
check "$NAME: the run stops, writes nothing at either path, and puts everything back" \
  '[ "$RC" = 1 ] && grep -q "the test path holds backups that are not this test" "$T/out" && [ ! -s "$T/writes" ] && as_before && [ -e "$T/loaded/de.c-it-work.procession.preserve.serve" ]'

echo "-- every end"
NAME=hand_copy_under_preserves_identifier_is_removed_at_every_end
was_there() { grep -qx probe-preserve "$T/copies-then"; }
no_copy_left() { [ -z "$(find "$TMPDIR" "$T/darwin" -name 'probe-*')" ] && [ ! -e "$TMPDIR/preserve-first-backup-hand-test" ]; }
seed
rm -f "$T/copies-then"
: > "$T/sign-fails"
of_mine --only account
RC=$?
rm "$T/sign-fails"
check "$NAME: a stop" '[ "$RC" = 1 ] && grep -q "STOP: codesign did not sign probe-preserve" "$T/out" && was_there && no_copy_left'
# `time_limit` runs the script in a group of its own: the signals come from the copy, the script's child.
for signal in INT TERM HUP; do
  seed
  rm -f "$T/copies-then"
  echo "$signal" > "$T/signal"
  of_mine --only account
  RC=$?
  rm "$T/signal"
  check "$NAME: $signal" '[ "$RC" = 1 ] && grep -q "^INTERRUPTED$" "$T/out" && was_there && no_copy_left && as_before'
done

echo
if [ "$FAILS" = 0 ]; then echo "all passed"; exit 0; fi
echo "$FAILS failed; the last output:"
tail -n 40 "$T/out"
exit 1
