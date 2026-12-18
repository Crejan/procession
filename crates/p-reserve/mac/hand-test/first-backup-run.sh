#!/bin/sh
# The operator's hand test of preserve's first backup and restore on a Mac, as one run with one record: preserve's bound
# key as pledge made it at setup, the first backup to the site's target, a restore, the question before contents are
# read, the schedule with its gates, the provider's account, what preserve and pledge refuse, and preserve's app as the
# package installs it. Nothing of it has run on a Mac before.
#
# It runs against YOUR OWN pledge and preserve, not against directories of its own: preserve's key and the site's target
# are only there for the pledge that launchd serves, and preserve's state directory on a Mac is fixed. Before it can run:
#   1. the signed package of the checkout's commit is installed;
#   2. you have set pledge up for yourself from a site bundle with a backup (`pledge setup FILE`), the administrator has
#      run `person enrol --in-person` with your enrolment file, and the bound key's line is in the account at the provider
#      (by the site's converge, or by hand where none reaches it), so that the account holds preserve's key.
# The run stops and says so where one of that is missing. The release candidate's session (ci/hand-test/session.sh
# --rc 2) runs it; step 1 is the session's own.
#
# It never writes at the site's path (the target's backup.path, where your own repository lies, perhaps Atticus's or preserve's
# own). Every writing step goes to the test path: the site's path with -hand-test added to its last segment, in the same account.
# The site's path is only read, once (`preserve snapshots`, the result into the record). Before its first write the run reads the
# test path too: where that holds a backup that is not this test's, or cannot be read, it stops and writes nothing; it never
# falls back to the site's path. Where preserve's daemon has a backup or prune running, it stops before it changes anything.
#
# What it changes and puts back, also when it fails or is interrupted: preserve's configuration and ledger, your
# ~/.backup_excludes and preserve's choices.json (moved aside and restored), pledge's copy of the site's target (backup/site.json:
# it names the test path for the whole run, and is your own file again only at the end or with --undo), the two launch agents
# (preserve's is stopped for the run and started at its end, after the files are back). preserve's app, where this run opened it, is ended, and the one file you restore with
# it is removed; where the run breaks off while you have preserve's Full Disk Access switched off, it says so: switch it on
# again yourself. For the app it overwrites the clipboard. What it leaves, on purpose: the repository password of this Mac (made once; you are
# told to put it into your password manager), the test repository at the provider, beside your own, with the test's snapshots of
# one small directory and one file of 64 MiB (it counts in the provider's space), and, between two runs, the note of one snapshot for the check of the provider's
# snapshots. It never writes the password into the record or any file of its own.
#
# On the Mac, in Terminal of the logged-in session (not over ssh), from the root of the checkout:
#   sh crates/p-reserve/mac/hand-test/first-backup-run.sh                  every property
#   sh crates/p-reserve/mac/hand-test/first-backup-run.sh --only pruned    only the named ones, a comma between them
#   sh crates/p-reserve/mac/hand-test/first-backup-run.sh --undo           puts back what a killed run left
# It takes no value: the commit is the checkout's, the identity and team those of the keychain's Developer ID Application
# identity (one question where there are several). --team, --identity and --target-dir are for a script that calls this
# one; --any-os, FIRST_ROOT, FIRST_TTY, FIRST_SHOWN and APP_WAIT are for its test (tests/first-backup-run-test.sh).
#
# The properties, each with the hand checks it holds by the names of the records:
#   first      mac_backup_key_is_the_enrolled_bound_key; the repository made and the first backup, read from a snapshot,
#              the hold released after it; a restore equal byte for byte, with its modes and times
#   asks       browse_asks_the_person_from_a_launch_agent, no_front_end_approves, command_line_asks_too,
#              check_and_verify_ask_on_a_mac, and the restore over the daemon's socket
#   schedule   the holds of the schedule's gates (power, network, a quiet moment) and what the three commands behind them
#              really print on this Mac
#   account    mac_account_is_confined_to_its_path (the listing shows the test path and the site's path; the account's directory
#              holds both of your repositories). mac_account_quota_holds is not in this session: at a host of the site's own
#              the site's probe shows it, and a storage box has no quota per account.
#   pruned     provider_snapshot_holds_what_a_mac_pruned, in the test repository. It needs a snapshot of the provider taken
#              after a backup of an earlier run: on the first day it says "not shown", and `--only pruned` shows it later.
#              The account's own listing of .zfs/snapshot decides how: where it names snapshots the pruned backup is read
#              back from one, where it names none the run waits, and where the directory is not there or refused the run
#              prunes as before and prints one block for the operator to run as the main account of the box, from the host that
#              writes the site's own repository, whose answer takes the place of the read-back.
#   refusals   mac_configuration_names_no_target, mac_configuration_names_no_dump_source,
#              mac_backup_logs_in_only_to_the_pinned_host
#   relay      relay_answers_only_its_ssh, bound_key_serves_only_preserve (another program of yours, through pledge's agent
#              socket, gets no login to the account), and preserve's own login meanwhile. The rows of pledge's bound key
#              service itself are not here: crates/p-ledge/mac/hand-test/bound-run.sh and setup-run.sh hold them.
#   xpctarget  backup_target_only_from_pledge, target_service_serves_only_preserve
#   form       release_never_takes_the_development_form, checkout_build_reads_as_no_team
#   appsetup   setup_shows_no_key_line_and_the_password_once, in preserve's app, before the first backup. The password is
#              shown once in a Mac's life: where it was made before, only the rest is looked at and this is "not shown".
#   app        preserve's app as a person sees and uses it (menu bar, each pane, a backup, a preview, a restore), and
#              browse_waits_for_macos_and_the_app_can_only_decline
#   appaccess  file_access_missing_is_shown_and_cleared_after_granting
#   appcounts  the_last_snapshot_holds_what_the_app_says_and_a_backup_of_nothing_warns: the files and size of the last
#              snapshot in preserve's app and in `preserve health`, equal to what the test's directory holds (that the
#              engine's total of a snapshot of a mount is the source's size is what only a Mac shows), and, with a
#              `.backup_excludes` of `*` in your home (the one list for every source), a backup of nothing with the reason
#              empty-snapshot and the exit code 1
#   appsettings  preserve_app_changes_what_is_backed_up_within_the_bounds: in preserve's app a folder is added and removed,
#              the last one cannot be, your home folder comes back; a line is added to what is left out and saved as
#              ~/.backup_excludes (mode 600, the lines as typed), a refused line is marked by its number and written
#              nowhere, a line broken by hand is shown, the standard list comes back; a folder added inside the home folder
#              is said to be in both, and the app offers to stop backing up the home folder; the schedule is changed in
#              Backup and kept (choices.json, mode 600), the next backup goes by it, the standard schedule comes back;
#              rules that keep fewer snapshots are counted by preserve (a dry run of the prune, nothing is forgotten) and
#              asked once before they are saved, the standard retention comes back; and where p-reserve.toml declares
#              the folders, the schedule or the retention the pane says so and offers no change.
#   notify     the_apps_notify_what_a_person_must_act_on_and_say_nothing_private: preserve's app asks macOS once for
#              notifications (alerts and sound, no badge); a pair's first backup says "First backup done"; a
#              ~/.backup_excludes with a line that cannot be used says "Backup needs your attention" and, on the lock
#              screen, no path and no name; where the person refused notifications, the window says so and opens the
#              system's settings. That an app outside the App Store posts with no entitlement is what this shows.
#   loginitem  the_apps_start_at_login_and_the_person_can_stop_it: each app, preserve's and pledge's, registers itself as
#              a login item at its first start (System Settings, General, Login Items), the menu's "Start at login"
#              switches it off and it stays off at the next start of the app.
# A person is needed for first, asks, schedule, account, pruned, appsetup, app, appaccess, appcounts, appsettings, notify
# and loginitem; those run first, and a bell says when you can go.
#
# How some checks differ from the records' words:
#   - mac_backup_logs_in_only_to_the_pinned_host changes the host key in pledge's copy of the target: a bundle is tagged
#     with the site's one-time code, so a bundle with another key cannot be made here.
#   - the account's names are listed by mac-probe, a copy signed under preserve's identifier: only such a program gets
#     preserve's login. It only reads names, it is signed with the hardened runtime (read back, or the run stops), and it
#     is removed right after the listing.
# What it does not show: the prompt leaving the screen after 60 seconds or after Ctrl-C; a repository path of several
# parts, where the site's path has one; pledge's app; that a release's pledge lets preserve's app in is package-run.sh's
# (--phase preserve-app) too.
#
# Exit code: 0 every property that ran is as expected (or pruned only waits for the provider's next snapshot), or the undo
# is done; 1 a property differed or was not shown, or something is left; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL
unset CDPATH CARGO_TARGET_DIR

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../.." && pwd -P) || exit 2
. "$ROOT/crates/p-ledge/mac/hand-test/found.sh" || exit 2

PRESERVE_ID=de.c-it-work.procession.preserve
OTHER_ID=de.c-it-work.procession.preserve.other
PLEDGE_AGENT=de.c-it-work.procession.pledge.serve
PRESERVE_AGENT=de.c-it-work.procession.preserve.serve
TARGET_SERVICE=de.c-it-work.procession.pledge.target
IMPOSTOR=de.c-it-work.procession.preserve.hand-test.impostor
HELPER_RUN=/private/var/run/de.c-it-work.procession.preserve.helper
EVERY="appsetup first asks schedule account pruned app appaccess appcounts appsettings notify loginitem refusals relay xpctarget form"
ATTENDED="appsetup first asks schedule account pruned app appaccess appcounts appsettings notify loginitem"

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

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
# site MEMBER: of the target pledge keeps.
site() { json "$SITE_JSON" "backup.$1"; }

ONLY='' TEAM='' IDENTITY='' TARGET='' UNDO=0 ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --only) [ "$#" -ge 2 ] || refuse "--only needs names"; ONLY=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] || refuse "--team needs a value"; TEAM=$2; shift 2 ;;
    --identity) [ "$#" -ge 2 ] || refuse "--identity needs a value"; IDENTITY=$2; shift 2 ;;
    --target-dir) [ "$#" -ge 2 ] || refuse "--target-dir needs a directory"; TARGET=$2; shift 2 ;;
    --undo) UNDO=1; shift ;;
    --any-os) ANY_OS=1; shift ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

[ -n "${HOME:-}" ] || refuse "HOME is not set"
SYS=${FIRST_ROOT:-}
TTY=${FIRST_TTY:-/dev/tty}
SHOWN=${FIRST_SHOWN:-/dev/tty}
UID_NOW=$(id -u) || exit 2
tmp=${TMPDIR:-/tmp}
WORK=${tmp%/}/preserve-first-backup-hand-test
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/first-backup.state
CANDIDATE=$RECORDS/first-backup.candidate
SRC=$HOME/preserve-hand-test-source
PRES=$SYS/usr/local/bin/preserve
PLEDGE=$SYS/usr/local/bin/pledge
AGENTS=$SYS/Library/LaunchAgents
PSTATE="$HOME/Library/Application Support/p-reserve"
CONFIG=$PSTATE/p-reserve.toml
LEDGER=$PSTATE/ledger.prom
SOCKET=$PSTATE/p-reserve.sock
SITE_JSON="$HOME/Library/Application Support/pledge/backup/site.json"
APPB=$SYS/Applications/preserve.app
APP_PROGRAM=$APPB/Contents/MacOS/preserve-app
PLEDGE_APPB=$SYS/Applications/pledge.app
PLEDGE_APP_PROGRAM=$PLEDGE_APPB/Contents/MacOS/pledge-app
# What each app keeps of having offered its login item: the person's own record, which this run puts back to "not offered".
LOGIN_DOMAIN_PRESERVE=de.c-it-work.procession.preserve.app
LOGIN_DOMAIN_PLEDGE=de.c-it-work.procession.pledge.app
LOGIN_KEY=de.c-it-work.procession.loginItemOffered
LOCK_WAIT=${LOCK_WAIT:-10}
# The one file the person restores with the app.
APPOUT=$HOME/preserve-app-restored.txt
APP_WAIT=${APP_WAIT:-180}

# -- what is put back ------------------------------------------------------------------------------------------------------------
# save NAME FILE: keeps FILE as it is now, once, so that restore can put it back or take away what was not there.
save() {
  [ ! -e "$STATE/$1.path" ] || return 0
  if [ -e "$2" ]; then cp -p "$2" "$STATE/$1.saved" || return 1; fi
  printf '%s\n' "$2" > "$STATE/$1.path"
}
# restore NAME: FILE of save NAME is as it was. The saved copy stays, so that this can be done again.
restore() {
  [ -e "$STATE/$1.path" ] || return 0
  file=$(cat "$STATE/$1.path")
  [ -n "$file" ] || return 1
  if [ -e "$STATE/$1.saved" ]; then cp -p "$STATE/$1.saved" "$file"
  else rm -f "$file"
  fi
}

loaded() { launchctl print "gui/$UID_NOW/$1" > /dev/null 2>&1; }
# agent_up LABEL: the package's launch agent is loaded and started anew.
agent_up() {
  loaded "$1" || launchctl bootstrap "gui/$UID_NOW" "$AGENTS/$1.plist" || return 1
  launchctl kickstart -k "gui/$UID_NOW/$1"
}

# put_back: ends what the run started and restores what it changed. 0: nothing is left.
put_back() {
  left=0
  if [ -d "$STATE" ]; then
    if [ -f "$STATE/pids" ]; then
      while IFS=' ' read -r pid words; do
        case "$pid" in ''|*[!0-9]*) continue ;; esac
        # Only a process that is still the one this run started. -ww: ps cuts a command line at the width of the terminal
        # (or of COLUMNS) otherwise, and a long path of the program is no longer found in it.
        case "$(ps -ww -p "$pid" -o command= 2> /dev/null)" in *"$words"*) kill "$pid" 2> /dev/null ;; esac
      done < "$STATE/pids"
    fi
    if loaded "$IMPOSTOR"; then launchctl bootout "gui/$UID_NOW/$IMPOSTOR" > /dev/null 2>&1; fi
    if loaded "$IMPOSTOR"; then echo "the launch agent $IMPOSTOR is still loaded" >&2; left=1; fi
    # In this order: preserve's agent stopped, the configuration and what goes with it, then the target, then the agent. The
    # target is the person's own file again only here and in --undo: inside a run it goes back to the test target.
    if [ -e "$STATE/agent-stopped" ] || [ -e "$STATE/config.path" ]; then
      ! loaded "$PRESERVE_AGENT" || launchctl bootout "gui/$UID_NOW/$PRESERVE_AGENT" > /dev/null 2>&1
    fi
    for name in config ledger excludes choices site; do
      restore "$name" || { echo "not restored: $(cat "$STATE/$name.path") (the copy is $STATE/$name.saved)" >&2; left=1; }
    done
    # The agents of the package, where this run stopped one or gave preserve's another configuration.
    if [ -e "$STATE/pledge-out" ] && [ -e "$AGENTS/$PLEDGE_AGENT.plist" ]; then
      agent_up "$PLEDGE_AGENT" > /dev/null 2>&1 || { echo "pledge's launch agent is not loaded" >&2; left=1; }
    fi
    if { [ -e "$STATE/agent-stopped" ] || [ -e "$STATE/config.path" ]; } && [ -e "$AGENTS/$PRESERVE_AGENT.plist" ]; then
      agent_up "$PRESERVE_AGENT" > /dev/null 2>&1 || { echo "preserve's launch agent did not start" >&2; left=1; }
    fi
    # Only where this run asked for that restore: the name was free then.
    if [ -e "$STATE/app-restore" ]; then rm -f "$APPOUT"; fi
    if [ -e "$STATE/access-off" ]; then
      echo "Full Disk Access of /usr/local/bin/preserve may still be off: System Settings, Privacy and Security, Full Disk Access: switch it on." >&2
    fi
    if [ -f "$STATE/short" ]; then
      short=$(cat "$STATE/short")
      case "$short" in /tmp/preserve-first-??????) rm -rf "${short:?}" ;; esac
    fi
  fi
  if [ -f "$SRC/.made-by-first-backup-run" ]; then rm -rf "${SRC:?}"; fi
  if [ -f "$WORK/.made-by-first-backup-run" ]; then rm -rf "${WORK:?}"; fi
  if [ -e "$WORK" ]; then echo "$WORK is still there" >&2; left=1; fi
  if [ "$left" = 0 ] && [ -d "$STATE" ]; then rm -rf "${STATE:?}"; fi
  return "$left"
}

if [ "$UNDO" = 1 ]; then
  if put_back; then echo "undone: nothing of a run is left"; exit 0; fi
  echo "something is left (above)"
  exit 1
fi

# -- the start: nothing is changed before all of it holds ------------------------------------------------------------------------
PROPS=''
for p in $(printf '%s' "${ONLY:-$EVERY}" | tr ',' ' '); do
  case " $EVERY " in *" $p "*) PROPS="$PROPS $p" ;; *) refuse "no property is called $p; they are: $EVERY" ;; esac
done
wants() { for p in "$@"; do case " $PROPS " in *" $p "*) return 0 ;; esac; done; return 1; }

[ "$ANY_OS" = 1 ] || [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$UID_NOW" != 0 ] || refuse "run this in your own account, not as root"
[ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
for tool in git cargo perl codesign security launchctl shasum nc tmutil getconf ssh ssh-keygen; do
  command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not there"
done
HEAD_COMMIT=$(git -C "$ROOT" rev-parse --verify HEAD 2> /dev/null) || refuse "$ROOT is no git checkout with a commit"
COMMIT12=$(git -C "$ROOT" rev-parse --short=12 HEAD)
[ -z "$(git -C "$ROOT" status --porcelain -- crates Cargo.lock Cargo.toml)" ] \
  || refuse "crates, Cargo.lock or Cargo.toml differ from the commit: the run is for a commit"
for f in "$PRES" "$PLEDGE" "$AGENTS/$PLEDGE_AGENT.plist" "$AGENTS/$PRESERVE_AGENT.plist"; do
  [ -e "$f" ] || refuse "$f is not there: install the signed package of this commit first (doc/mvp-install.md, section 2)"
done
case "$("$PLEDGE" --version 2> /dev/null)" in
  *"built from $COMMIT12"*) ;;
  *) refuse "the installed package is not of this commit $COMMIT12: $("$PLEDGE" --version 2>&1 | head -n 1)" ;;
esac
[ -f "$SITE_JSON" ] || refuse "pledge keeps no backup target ($SITE_JSON is not there). Set pledge up for yourself first,
from a site bundle with a backup: $PLEDGE setup FILE.pledge ; send the enrolment file it names to the administrator, and
run this again once the administrator has enrolled you (person enrol --in-person) and the bound key's line is in the account
at the provider (by the site's converge, or by hand where none reaches it)."
# The test path: where every writing step of this run goes. The site's path is only read.
REAL_PATH=$(site path) || refuse "pledge's copy of the target has no backup.path"
case "$REAL_PATH" in
  ''|/*|*/|*//*|.|..|./*|../*|*/.|*/..|*/./*|*/../*) refuse "the site's backup.path is not a plain relative path: this run cannot name a test path beside it" ;;
esac
TEST_PATH=$REAL_PATH-hand-test
[ "$TEST_PATH" != "$REAL_PATH" ] || refuse "the test path is the site's path"
[ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-reserve/mac/hand-test/first-backup-run.sh --undo"
[ ! -e "$WORK" ] || refuse "$WORK is there: sh crates/p-reserve/mac/hand-test/first-backup-run.sh --undo"
[ ! -e "$SRC" ] || refuse "$SRC is there and this script did not just make it: look at it and move it away"
if wants appsetup app appaccess appcounts appsettings notify loginitem; then
  for tool in open pbcopy pbpaste pgrep; do command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not there"; done
  [ -x "$APP_PROGRAM" ] || refuse "$APPB is not there: install the signed package of this commit first"
  ! pgrep -f "$APP_PROGRAM" > /dev/null 2>&1 || refuse "preserve's app is running: quit it first (the drive symbol in the menu bar, Quit)"
  [ ! -e "$APPOUT" ] && [ ! -L "$APPOUT" ] || refuse "$APPOUT is there: move it away, the run restores a file under that name"
fi
if wants loginitem; then
  [ -d "$PLEDGE_APPB" ] || refuse "$PLEDGE_APPB is not there: install the signed package of this commit first"
  ! pgrep -f "$PLEDGE_APP_PROGRAM" > /dev/null 2>&1 || refuse "pledge's app is running: quit it first (the key symbol in the menu bar, Quit)"
fi

if [ -z "$IDENTITY" ] || [ -z "$TEAM" ]; then
  found=$(mktemp "${tmp%/}/preserve-first-found.XXXXXX") || refuse "cannot make a temporary file"
  security find-identity -v -p codesigning > "$found" 2>&1
  developer_identities "$found" > "$found.developer"
  pick "$found.developer" "Developer ID Application identities" < "$TTY" || PICKED=''
  rm -f "$found" "$found.developer"
  [ -n "$PICKED" ] || refuse "no Developer ID Application identity was found or chosen: security find-identity -v -p codesigning"
  IDENTITY=${PICKED%% *}
  TEAM=$(team_of "${PICKED#* }")
fi
case "$TEAM" in
  [A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]) ;;
  *) refuse "the team is ten capital letters or digits" ;;
esac

mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
RECORD=$RECORDS/first-backup-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
exec 3< "$TTY" || refuse "cannot read $TTY"
( umask 077; mkdir "$STATE" ) || refuse "cannot make $STATE"
mkdir -p "$WORK/bin" "$WORK/tmp" || refuse "cannot make $WORK"
: > "$WORK/.made-by-first-backup-run"
WORK=$(cd "$WORK" && pwd -P) || exit 2
[ -n "$TARGET" ] || TARGET=$WORK/target
TMPD=$(getconf DARWIN_USER_TEMP_DIR) || TMPD=${tmp%/}/
TMPD=${TMPD%/}/

# -- saying, and judging -----------------------------------------------------------------------------------------------------------
redact() { sed -e "s/$TEAM/<team>/g" -e "s/${IDENTITY:-<identity>}/<identity>/g"; }
note() { printf '%s\n' "$*" | redact >> "$RECORD"; }
say() { note "$*"; printf '%s\n' "$*"; }
# keep FILE...: their contents in the record.
keep() { for f in "$@"; do [ ! -s "$f" ] || redact < "$f" | sed 's/^/  | /' >> "$RECORD"; done; }

P=''
begin() { P=$1; eval "RAN_$P=1"; say ""; say "== $P: $2"; }
ok() { say "ok        $1"; }
bad() { say "DIFFERS   $1: $2"; eval "BAD_$P=1"; }
miss() { say "NOT SHOWN $1: $2"; eval "MISS_$P=1"; }
see() { say "to see    $1: $2"; }
# expect NAME STATUS WHY: ok where STATUS is 0.
expect() { if [ "$2" = 0 ]; then ok "$1"; else bad "$1" "$3"; fi; }
# yes_if COMMAND...: 0 or 1, for expect.
is() { if "$@" > /dev/null 2>&1; then echo 0; else echo 1; fi; }
has() { grep -qF -- "$2" "$1"; }
first_lines() { head -n 3 "$1" 2> /dev/null | tr '\n' ' '; }

drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }
answer() {
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  note "answered: $ANSWER"
}
wait_return() { drop_typed; say "$1"; printf 'Press return: '; read -r _ <&3 || true; }
# confirm NAME QUESTION: y is as expected, `unknown` is not shown, anything else is what was seen instead.
confirm() {
  drop_typed
  say "$2"
  printf 'Type y, or what you see instead, or unknown, then return: '
  answer
  case "$ANSWER" in
    y) ok "$1" ;;
    unknown) miss "$1" "the person does not know" ;;
    *) bad "$1" "the person saw: $ANSWER" ;;
  esac
}

# limit SECONDS COMMAND...: the command, ended after SECONDS. macOS has no `timeout`.
limit() { perl -e 'alarm shift @ARGV; exec { $ARGV[0] } @ARGV; exit 127' "$@"; }
# pres NAME ARGUMENTS...: the installed preserve; RC, its output in $WORK/NAME.out and .err, both in the record.
pres() {
  name=$1
  shift
  note "+ preserve $*"
  limit 900 "$PRES" "$@" < /dev/null > "$WORK/$name.out" 2> "$WORK/$name.err"
  RC=$?
  note "exit $RC"
  keep "$WORK/$name.out" "$WORK/$name.err"
}
# site_set MEMBER VALUE: pledge's copy of the target says VALUE there; `restore site` puts it back.
site_set() {
  save site "$SITE_JSON" || return 1
  ( umask 077
    perl -MJSON::PP -e '
      my ($from, $to, $k, $v) = @ARGV; open my $f, "<", $from or die; local $/;
      my $d = JSON::PP->new->utf8->decode(scalar <$f>); $d->{backup}{$k} = $v;
      open my $o, ">", $to or die; print $o JSON::PP->new->utf8->canonical->encode($d); close $o or die' \
      "$SITE_JSON" "$SITE_JSON.hand-test" "$1" "$2" ) && mv "$SITE_JSON.hand-test" "$SITE_JSON"
}
# use_test_target: pledge's copy of the target names the test path, for the whole run; `test_target_back` returns to it
# after a check changed a member. Only put_back and --undo restore the person's own file.
use_test_target() {
  site_set path "$TEST_PATH" || return 1
  cp -p "$SITE_JSON" "$STATE/site-test.saved" && printf '%s\n' "$SITE_JSON" > "$STATE/site-test.path"
}
test_target_back() { restore site-test; }
# known_hosts FILE: the site's host key as preserve pins it.
known_hosts() {
  if [ "$(site port)" = 22 ]; then printf '%s %s\n' "$(site host)" "$(site host_key)" > "$1"
  else printf '[%s]:%s %s\n' "$(site host)" "$(site port)" "$(site host_key)" > "$1"
  fi
}
snapshots_now() { tmutil listlocalsnapshots / 2> /dev/null | grep '^com.apple.TimeMachine\.' | sort; }
# sums DIR: the SHA-256 of every file below DIR, by its name there.
sums() { (cd "$1" 2> /dev/null && find . -type f ! -name .made-by-first-backup-run -exec shasum -a 256 {} + | sort -k 2); }
# modes DIR: the mode and the modification time in seconds of every file below DIR.
modes() {
  (cd "$1" 2> /dev/null && find . -type f ! -name .made-by-first-backup-run | sort \
    | perl -ne 'chomp; my @s = lstat $_; printf "%o %d %s\n", $s[2] & 07777, $s[9], $_')
}
# background WORDS PID: a process of this run, which put_back may end.
background() { printf '%s %s\n' "$2" "$1" >> "$STATE/pids"; }

# -- the daemon's socket -----------------------------------------------------------------------------------------------------------
cat > "$WORK/client.pl" <<'CLIENT'
# client.pl SOCKET SECONDS REQUEST...: each REQUEST is a request without schema_version and id; they are sent one after
# the other, each once the one before is answered and, where it made a job, the job has ended. Every line is printed.
use strict; use warnings; use IO::Socket::UNIX; use JSON::PP;
my ($path, $seconds, @requests) = @ARGV;
$| = 1; alarm $seconds;
my $socket = IO::Socket::UNIX->new(Peer => $path) or do { print "no-socket: $!\n"; exit 3 };
$socket->autoflush(1);
my $json = JSON::PP->new->canonical;
sub put { print $socket $json->encode($_[0]), "\n" }
sub get { my $line = <$socket>; defined $line or do { print "closed\n"; exit 3 }; print $line; return $json->decode($line) }
put({ schema_version => 1, type => "hello", client => "hand-test" }); get();
my $n = 0;
my %ended;
sub note_job { my $m = shift; $ended{ $m->{job}{job} } = 1 if ref $m->{job} eq "HASH" && ($m->{job}{state} // "") eq "finished" }
for my $text (@requests) {
  my $request = $json->decode($text);
  $request->{schema_version} = 1; $request->{id} = "" . ++$n;
  put($request);
  my $answer;
  while (!$answer) {
    my $m = get(); note_job($m);
    $answer = $m if ($m->{type} // "") =~ /^(answer|error)$/ && ($m->{id} // "") eq "$n";
  }
  my $job = ref $answer->{result} eq "HASH" && $answer->{result}{accepted} ? $answer->{result}{job} : undef;
  while (defined $job && !$ended{$job}) { note_job(get()) }
}
CLIENT
cat > "$WORK/decline.pl" <<'DECLINE'
# decline.pl SOCKET SECONDS PATH: a second front end. It subscribes to the questions, and while the first is open sends
# what it has (status, a word that would say yes, a listing of its own) and then says no to every question.
use strict; use warnings; use IO::Socket::UNIX; use JSON::PP;
my ($path, $seconds, $listed) = @ARGV;
$| = 1; alarm $seconds;
my $socket = IO::Socket::UNIX->new(Peer => $path) or do { print "no-socket: $!\n"; exit 3 };
$socket->autoflush(1);
my $json = JSON::PP->new->canonical;
sub put { print $socket $json->encode({ schema_version => 1, %{ $_[0] } }), "\n" }
sub get { my $line = <$socket>; defined $line or do { print "closed\n"; exit 3 }; print $line; return $json->decode($line) }
put({ type => "hello", client => "hand-test-second" }); get();
put({ type => "subscribe", id => "s", topics => ["questions"] });
my ($sent, $n, %seen) = (0, 0);
while (1) {
  my $m = get();
  last if ($m->{id} // "") eq "own" && ($m->{type} // "") =~ /^(answer|error)$/;
  my $q = $m->{question};
  next unless ($m->{topic} // "") eq "questions" && ref $q eq "HASH" && !$q->{closed} && !$seen{ $q->{question} }++;
  if (!$sent++) {
    put({ type => "status", id => "st" });
    put({ type => "approve", id => "yes", question => $q->{question} });
    put({ type => "ls", id => "own", target => "site", snapshot => "latest", path => $listed });
    sleep 5;
  }
  put({ type => "decline", id => "d" . ++$n, question => $q->{question} });
}
DECLINE
# daemon SECONDS REQUEST...: seconds are an argument, because macOS's sh keeps `NAME=value function` after the call.
daemon() { seconds=$1; shift; limit "$((seconds + 10))" perl "$WORK/client.pl" "$SOCKET" "$seconds" "$@"; }
# daemon_up: preserve's launch agent, started anew with the configuration as it is now, answers on its socket.
daemon_up() {
  agent_up "$PRESERVE_AGENT" >> "$RECORD" 2>&1 || return 1
  n=0
  while [ "$n" -lt 30 ]; do
    daemon 5 > /dev/null 2>&1 && return 0
    sleep 1; n=$((n + 1))
  done
  return 1
}
# reply FILE ID: the line of FILE that answers the request ID, into $WORK/reply.
reply() { grep -E "\"id\":\"$2\"" "$1" | head -n 1 > "$WORK/reply"; [ -s "$WORK/reply" ]; }
code_of() { reply "$1" "$2" && json "$WORK/reply" code; }
reason_of() { reply "$1" "$2" && json "$WORK/reply" reason; }

# -- the configurations ----------------------------------------------------------------------------------------------------------
base_config() {
  printf '[[source]]\nname = "hand-test"\npath = "%s"\n\n[[pair]]\nsource = "hand-test"\ntarget = "site"\n' "$SRC"
}
# configure TEXT-COMMAND...: preserve's configuration is what the command prints.
configure() { save config "$CONFIG" && save ledger "$LEDGER" && "$@" > "$WORK/config.toml" && cp "$WORK/config.toml" "$CONFIG" && chmod 600 "$CONFIG"; }

# -- the end -----------------------------------------------------------------------------------------------------------------------
NOW='' STOPPED=0 WAITS=0
# The run's own output: a signal can arrive while a command's redirection is in force, and the end is for the person.
exec 6>&1 7>&2
finish() {
  exec 1>&6 2>&7
  trap '' HUP INT TERM
  trap - EXIT
  say ""
  if put_back > "$WORK.undo" 2>&1; then left=0; else left=1; fi
  [ ! -s "$WORK.undo" ] || { keep "$WORK.undo"; cat "$WORK.undo"; }
  rm -f "$WORK.undo"
  say "== result"
  say "commit: $HEAD_COMMIT"
  fails=0
  for p in $PROPS; do
    eval "ran=\${RAN_$p:-0} bad=\${BAD_$p:-0} miss=\${MISS_$p:-0}"
    if [ "$bad" = 1 ]; then word=differs
    elif [ "$ran" = 0 ] || [ "$miss" = 1 ]; then word="not shown"
    else word="as expected"
    fi
    # A property the run broke off in is not shown, whatever it had by then.
    [ "$p" != "$NOW" ] || [ "$bad" = 1 ] || word="not shown"
    say "$p: $word"
    # Waiting for the provider's next snapshot is what the first run of a Mac ends with: no fault.
    [ "$word" = "as expected" ] || { [ "$p" = pruned ] && [ "$word" = "not shown" ] && [ "$WAITS" = 1 ]; } || fails=1
  done
  [ "$STOPPED" = 0 ] || { say "the run broke off"; fails=1; }
  if [ "$left" = 0 ]; then say "what the run changed is put back"
  else say "STILL THERE: sh crates/p-reserve/mac/hand-test/first-backup-run.sh --undo"; fails=1
  fi
  say "left on purpose: the repository password in $PSTATE, and the test repository at the provider, beside your own (it holds this test's snapshots only)"
  say "the record, to send back:"
  say "$RECORD"
  exit "$fails"
}
stop() { say "STOP: $*"; STOPPED=1; finish; }
trap 'STOPPED=1; finish' EXIT
trap 'exec 1>&6 2>&7; say "INTERRUPTED"; STOPPED=1; finish' HUP INT TERM

note "preserve's first backup and restore on a Mac, hand test"
note "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
note "HEAD: $HEAD_COMMIT"
note "macOS: $(sw_vers -productVersion 2> /dev/null) ($(sw_vers -buildVersion 2> /dev/null))"
note "uname: $(uname -srm)"
note "properties:$PROPS"
[ "$ANY_OS" = 0 ] || note "NOT A MAC: --any-os was given; this record shows nothing of a Mac"

# -- the programs of the test: nobody is needed ------------------------------------------------------------------------------------
build() { # words, cargo arguments...
  what=$1
  shift
  say "building $what (nobody is needed): cargo build $*"
  (cd "$ROOT" && cargo build "$@" --target-dir "$TARGET") < /dev/null > "$WORK/cargo.out" 2>&1 && return 0
  tail -n 20 "$WORK/cargo.out" | redact | tee -a "$RECORD"
  stop "$what did not build"
}
if wants account pruned xpctarget; then
  build "the test's tool" -p p-reserve-core --features engine-rustic --example mac-probe
  cp "$TARGET/debug/examples/mac-probe" "$WORK/bin/mac-probe" || stop "cannot copy the tool"
fi
if wants form; then
  # With the features the session's other parts build it with, so that none replaces another's program.
  build "preserve from the checkout" -p p-reserve --features engine-rustic --bin preserve
  cp "$TARGET/debug/preserve" "$WORK/bin/checkout-preserve" || stop "cannot copy preserve"
fi
# sign NAME IDENTIFIER: a copy of the tool, signed by the team under IDENTIFIER, or ad hoc where it is `-`. A copy of the
# team's has the hardened runtime, as a release's programs do: without it code could be loaded into it.
sign() {
  cp "$WORK/bin/mac-probe" "$WORK/bin/$1" || stop "cannot copy the tool"
  if [ "$2" = - ]; then codesign --force --sign - "$WORK/bin/$1" < /dev/null > "$WORK/sign.out" 2>&1
  else codesign --force --options runtime --identifier "$2" --sign "$IDENTITY" "$WORK/bin/$1" < /dev/null > "$WORK/sign.out" 2>&1
  fi || { keep "$WORK/sign.out"; stop "codesign did not sign $1"; }
  [ "$2" = - ] && return 0
  codesign --display --verbose=2 "$WORK/bin/$1" < /dev/null > "$WORK/sign.out" 2>&1
  grep -q 'flags=0x[0-9a-f]*([a-z,-]*runtime' "$WORK/sign.out" || {
    keep "$WORK/sign.out"; rm -f "$WORK/bin/$1"; stop "$1 was not signed with the hardened runtime"
  }
}
if wants xpctarget; then
  drop_typed
  say "Signing the test's tool. Where the keychain asks for its password: Allow, never Always Allow."
  sign probe-adhoc -
  sign probe-other "$OTHER_ID"
fi

# -- preserve's app ----------------------------------------------------------------------------------------------------------------
# The installed app against your own preserve and pledge. What it shows, you say; what a button did, the script reads from
# preserve and from this Mac. The clipboard's content is never kept or written down: only its length is taken.
APP_PID=''
app_runs() { [ -n "$APP_PID" ] && kill -0 "$APP_PID" 2> /dev/null; }
app_close() {
  ! app_runs || kill "$APP_PID" 2> /dev/null
  APP_PID=''
}
app_open() {
  app_close
  note "+ open -n $APPB"
  open -n "$APPB" < /dev/null > "$WORK/open.out" 2>&1 || { keep "$WORK/open.out"; return 1; }
  n=0
  until APP_PID=$(pgrep -f "$APP_PROGRAM" 2> /dev/null | head -n 1) && [ -n "$APP_PID" ]; do
    [ "$n" -lt 20 ] || return 1
    sleep 1; n=$((n + 1))
  done
  background "$APP_PROGRAM" "$APP_PID"
}
# app_start: preserve's daemon with the test's configuration, and the app. Where either does not come, the property differs.
app_start() {
  daemon_up || { bad "preserve serve by its launch agent" "it does not answer on $SOCKET"; return 1; }
  app_open || { bad "preserve's app" "$APPB does not run"; return 1; }
  say "preserve's app is open: the drive symbol in the menu bar. Where no window shows, choose Open window there."
}
clipboard_bytes() { pbpaste 2> /dev/null | wc -c | tr -d ' '; }
# waited COMMAND...: whether the command succeeds within APP_WAIT seconds.
waited() {
  n=0
  until "$@" > /dev/null 2>&1; do
    [ "$n" -lt "$APP_WAIT" ] || return 1
    sleep 2; n=$((n + 2))
  done
}
password_there() { [ -f "$PSTATE/repository-password" ]; }
app_gone() { ! app_runs; }

p_appsetup() {
  begin appsetup "preserve's app at setup: no line of the key, and the repository password once"
  key=setup_shows_no_key_line_and_the_password_once
  made_before=0
  ! password_there || made_before=1
  app_start || return
  confirm "$key: no line of the key" "Choose Setup. Are steps 1 to 3 done, step 3 saying that pledge holds preserve's key for this login, with no line of a key anywhere and nothing to copy or send for it?"
  if [ "$made_before" = 1 ]; then
    miss "$key: the password once" "this Mac's repository password was made before; it is shown once in a Mac's life"
    confirm "$key: it is not shown again" "Press \"Take the site's target\". Does step 4 say that preserve made the password at an earlier setup and cannot show it again?"
  else
    printf 'first-backup-run marker' | pbcopy || { bad "the clipboard" "pbcopy failed"; return; }
    say "Have your password manager open. The app now shows this Mac's repository password ONCE. Never type or paste it into this terminal."
    say "Should the run break off before you have stored it, it is in $PSTATE/repository-password."
    wait_return "Press \"Take the site's target\", then press Copy beside the password. Do not press \"I have stored it\" yet."
    password_there && ok "$key: preserve made the password" || bad "$key: preserve made the password" "$PSTATE/repository-password is not there"
    bytes=$(clipboard_bytes)
    expect "$key: Copy put the password on the clipboard (43 characters)" "$([ "$bytes" = 43 ] && echo 0 || echo 1)" "the clipboard holds $bytes bytes"
    wait_return "Now paste it into your password manager and save it there; copy nothing else meanwhile. Then press \"I have stored it\" in the app."
    bytes=$(clipboard_bytes)
    expect "$key: leaving the step takes the password off the clipboard" "$([ "$bytes" = 0 ] && echo 0 || echo 1)" "the clipboard holds $bytes bytes: if the password is among them, copy something else now"
    confirm "$key: shown once" "Is the password gone from the window, step 4 saying that you have stored it?"
    confirm "$key: not again" "Choose Backup, then Setup again, and press \"Take the site's target\". Does step 4 say that preserve made the password at an earlier setup, and show none?"
  fi
  app_close
}

# snapshots_count: how many snapshots preserve lists at the site.
snapshots_count() { limit 120 "$PRES" snapshots site --format json < /dev/null 2> /dev/null | grep -o '"id"' | wc -l | tr -d ' '; }
more_snapshots() { [ "$(snapshots_count)" -gt "$1" ]; }

p_app() {
  begin app "preserve's app as a person sees and uses it"
  configure base_config || { bad "preserve's configuration" "cannot write it"; return; }
  app_start || return
  confirm "the menu bar" "Is there a drive symbol in the menu bar and no icon of preserve in the Dock, and does its menu show a line on how the backups stand, Back up now, Open window and Quit?"
  before=$(snapshots_count)
  wait_return "In that menu choose Back up now."
  say "waiting for the backup (up to $APP_WAIT seconds)"
  expect "Back up now in the menu makes a snapshot" "$(is waited more_snapshots "$before")" "preserve lists $(snapshots_count) snapshots, as before"
  confirm "the Backup pane" "Choose Backup in the window: the pair hand-test to site, how it stands, a last success today, and a button Back up now?"
  confirm "the Jobs pane" "Choose Jobs: the backup you just asked for, finished and done?"
  confirm "the Repository pane" "Choose Repository: the target site, how its last prune, check and restore test ended or that none ran, and buttons for the three?"
  ask=browse_waits_for_macos_and_the_app_can_only_decline
  confirm "$ask: the question" "Choose Snapshots and press Open on the newest. macOS asks for you: do NOT authenticate. Does the window show that macOS is asking you, with the seconds left and a button Decline, and no button that allows?"
  confirm "$ask: Decline" "Press Decline in the app, within the minute. Is macOS's prompt gone, and does the app say that the question was declined?"
  confirm "a folder of a snapshot" "Press Open on the newest snapshot again and now AUTHENTICATE. Do you see keep.txt and a folder sub?"
  confirm "the preview" "Select keep.txt and press Preview. Does it show a line that begins \"kept by the hand test of\"?"
  : > "$STATE/app-restore"
  wait_return "With keep.txt selected press Restore..., choose your home folder, name the file preserve-app-restored.txt and press Restore. Authenticate if macOS asks."
  expect "the restore from the app wrote the file" "$(is waited test -f "$APPOUT")" "$APPOUT is not there after $APP_WAIT seconds"
  if [ -f "$APPOUT" ]; then
    expect "and it is equal to the source" "$(is cmp "$SRC/keep.txt" "$APPOUT")" "$APPOUT differs from $SRC/keep.txt"
    confirm "the app says where it restored" "Does the app say that the restore is done, and where, with Show in Finder?"
    rm -f "$APPOUT"
  fi
  confirm "closing the window keeps the app" "Close the window. Is the drive symbol still there, and does Open window bring the window back?"
  wait_return "Now choose Quit in the menu."
  expect "Quit ends the app" "$(is waited app_gone)" "it still runs"
  app_close
}

# access_look NAME QUESTION: as confirm. Where it is not so, preserve is started anew and it is asked once more, so that
# the record says whether that is what it takes; the property differs all the same.
access_look() {
  drop_typed
  say "$2"
  printf 'Type y, or what you see instead, then return: '
  answer
  if [ "$ANSWER" = y ]; then ok "$1"; return; fi
  bad "$1" "the person saw: $ANSWER"
  daemon_up || return
  drop_typed
  say "preserve has been started anew. Click into another window and back into preserve's. $2"
  printf 'Type y, or what you see instead, then return: '
  answer
  see "$1, after preserve was started anew" "$ANSWER"
}

p_appaccess() {
  begin appaccess "missing Full Disk Access is shown, and cleared after granting"
  access=file_access_missing_is_shown_and_cleared_after_granting
  configure base_config || { bad "preserve's configuration" "cannot write it"; return; }
  app_start || return
  : > "$STATE/access-off"
  wait_return "System Settings, Privacy and Security, Full Disk Access: switch /usr/local/bin/preserve OFF. Then click into the window of preserve's app."
  access_look "$access: the notice" "Does the window show that preserve may not read all of your files, with a button Open settings?"
  confirm "$access: Open settings" "Press Open settings. Is System Settings at Full Disk Access?"
  wait_return "Switch /usr/local/bin/preserve ON again there, then click into the window of preserve's app."
  access_look "$access: cleared" "Is the notice about your files gone?"
  confirm "Full Disk Access is on again" "Is /usr/local/bin/preserve switched on again under Full Disk Access?"
  [ "$ANSWER" != y ] || rm -f "$STATE/access-off"
  app_close
}

# The person's own file of excludes is ~/.backup_excludes, one list for every source: it is saved first and put back after.
EXCLUDES=$HOME/.backup_excludes
counts_config() {
  printf '[[source]]\nname = "home"\npath = "%s"\n\n[[pair]]\nsource = "home"\ntarget = "site"\n' "$SRC"
}
tree_files() { find "$SRC" -type f | wc -l | tr -d ' '; }
tree_bytes() { find "$SRC" -type f -exec cat {} + 2> /dev/null | wc -c | tr -d ' '; }

p_appcounts() {
  begin appcounts "the files and size of the last snapshot, and a backup of nothing"
  key=the_last_snapshot_holds_what_the_app_says_and_a_backup_of_nothing_warns
  configure counts_config || { bad "preserve's configuration" "cannot write it"; return; }
  save excludes "$EXCLUDES" || { bad "$key" "cannot keep your $EXCLUDES"; return; }
  rm -f "$EXCLUDES"
  app_start || return
  before=$(snapshots_count)
  wait_return "In the menu choose Back up now."
  say "waiting for the backup (up to $APP_WAIT seconds)"
  expect "$key: Back up now makes a snapshot" "$(is waited more_snapshots "$before")" "preserve lists $(snapshots_count) snapshots, as before"
  files=$(tree_files)
  bytes=$(tree_bytes)
  pres counts health --format json
  expect "$key: health says the files of the snapshot ($files)" "$([ "$(json "$WORK/counts.out" pairs.0.last_snapshot.files)" = "$files" ] && echo 0 || echo 1)" \
    "it says $(json "$WORK/counts.out" pairs.0.last_snapshot.files)"
  expect "$key: and its bytes ($bytes, those of the test's directory)" "$([ "$(json "$WORK/counts.out" pairs.0.last_snapshot.bytes)" = "$bytes" ] && echo 0 || echo 1)" \
    "it says $(json "$WORK/counts.out" pairs.0.last_snapshot.bytes)"
  confirm "$key: the Backup pane" "Choose Backup. Does the pair home to site say \"The last backup holds $files files,\" and a size?"
  confirm "$key: the Snapshots pane" "Choose Snapshots and the target site. Does the newest snapshot say \"$files files,\" and a size?"
  printf '*\n' > "$EXCLUDES" && chmod 600 "$EXCLUDES" || { bad "$key" "cannot write the file of excludes"; restore excludes; app_close; return; }
  before=$(snapshots_count)
  wait_return "In the menu choose Back up now again. Your ~/.backup_excludes now leaves out everything."
  say "waiting for the backup (up to $APP_WAIT seconds)"
  expect "$key: a backup of nothing still stores a snapshot" "$(is waited more_snapshots "$before")" "preserve lists $(snapshots_count) snapshots, as before"
  pres empty health --format json
  expect "$key: health holds no file, the reason empty-snapshot and the exit code 1" \
    "$([ "$RC" = 1 ] && [ "$(json "$WORK/empty.out" pairs.0.last_snapshot.files)" = 0 ] && has "$WORK/empty.out" '"empty-snapshot"' && echo 0 || echo 1)" \
    "exit $RC, files $(json "$WORK/empty.out" pairs.0.last_snapshot.files)"
  confirm "$key: the Backup pane" "Does the pair say \"The last backup holds no files. Check what is left out.\", and does the menu bar say \"Backups need a look\"?"
  restore excludes
  app_close
}

# -- notifications and the login item --------------------------------------------------------------------------------------------
# The first backup of a pair, a list of excludes that cannot be used, and what the screen says while it is locked. A new pair
# (notify) has no record of earlier backups, so its first one is the one the app tells.
notify_config() {
  printf '[[source]]\nname = "notify"\npath = "%s"\n\n[[pair]]\nsource = "notify"\ntarget = "site"\n' "$SRC"
}

p_notify() {
  begin notify "preserve's app asks once for notifications and says nothing private"
  key=the_apps_notify_what_a_person_must_act_on_and_say_nothing_private
  configure notify_config || { bad "preserve's configuration" "cannot write it"; return; }
  save excludes "$EXCLUDES" || { bad "$key" "cannot keep your $EXCLUDES"; return; }
  rm -f "$EXCLUDES"
  app_start || return
  confirm "$key: the question" "Did macOS ask, when the app opened, whether preserve may send notifications (alerts and sound, no badge)? Allow them. macOS asks once in a Mac's life: where you answered it before, type unknown."
  before=$(snapshots_count)
  wait_return "In the menu choose Back up now."
  say "waiting for the backup (up to $APP_WAIT seconds)"
  expect "$key: Back up now makes a snapshot" "$(is waited more_snapshots "$before")" "preserve lists $(snapshots_count) snapshots, as before"
  confirm "$key: a first backup" "Did a notification say \"First backup done\" and \"Your Mac is backed up.\"? (It comes once, for a pair's first backup.)"
  printf '[broken\n' > "$EXCLUDES" && chmod 600 "$EXCLUDES" || { bad "$key" "cannot write your $EXCLUDES"; restore excludes; app_close; return; }
  wait_return "In the menu choose Back up now again. Your ~/.backup_excludes now holds a line that cannot be used."
  pres refused health --format json
  expect "$key: preserve says why nothing was stored: excludes-refused" "$(has "$WORK/refused.out" '"excludes-refused"' && echo 0 || echo 1)" "$(first_lines "$WORK/refused.out")"
  confirm "$key: it is told" "Did a notification say \"Backup needs your attention\" and \"Your list of what is left out cannot be used.\", with no path and no name of a folder?"
  wait_return "Choose Quit in the menu. Press return, and within $LOCK_WAIT seconds lock the screen (control-command-Q). The script opens the app again after $LOCK_WAIT seconds; it tells the state that is there once at its start."
  app_close
  sleep "$LOCK_WAIT"
  app_open || { bad "preserve's app" "$APPB does not run"; restore excludes; return; }
  confirm "$key: the locked screen" "Wake the screen. Was the notification of the excludes on the lock screen with the title and words above and nothing else, no path, no folder name, no site? (Type unknown where your Mac shows no notification on the lock screen.)"
  wait_return "Open System Settings, Notifications, preserve, and switch Allow Notifications off. Then in the app's menu choose Open window."
  confirm "$key: refused" "Does the window say that notifications are off for this app and that it shows the same here, with a button Open notification settings, and does the menu bar symbol still say how the backups stand?"
  wait_return "Press Open notification settings. Does System Settings open at Notifications? Then switch Allow Notifications on again for preserve."
  restore excludes
  app_close
}

# A login item is the system's, not the script's: the person looks at General, Login Items. The app's own record of having
# offered it is put back to "not offered" first, so that the first start of the app is the one this shows.
login_reset() { defaults delete "$1" "$LOGIN_KEY" > /dev/null 2>&1 || true; }

p_loginitem() {
  begin loginitem "the apps start at login, and the person can stop it"
  key=the_apps_start_at_login_and_the_person_can_stop_it
  login_reset "$LOGIN_DOMAIN_PRESERVE"
  login_reset "$LOGIN_DOMAIN_PLEDGE"
  configure base_config || { bad "preserve's configuration" "cannot write it"; return; }
  app_start || return
  confirm "$key: preserve's app" "Open System Settings, General, Login Items. Is preserve listed there and switched on (under Open at Login or Allow in the Background)? (If it says it needs your approval, allow it; the app's window says so too.)"
  confirm "$key: the switch" "Open the app's menu. Is there Start at login, ticked?"
  wait_return "Press Start at login in the menu, to switch it off. Then quit the app (menu, Quit)."
  app_close
  app_open || { bad "preserve's app" "$APPB does not run"; return; }
  confirm "$key: it stays off" "Is preserve gone from the switched-on login items, and is Start at login in the app's menu not ticked? (The app registers itself at its first start only.)"
  wait_return "Quit the app (menu, Quit)."
  app_close
  note "+ open -n $PLEDGE_APPB"
  open -n "$PLEDGE_APPB" < /dev/null > "$WORK/open.out" 2>&1 || { keep "$WORK/open.out"; bad "pledge's app" "$PLEDGE_APPB does not run"; return; }
  confirm "$key: pledge's app" "pledge's app is open (the key symbol in the menu bar). Is pledge now listed in General, Login Items, switched on, and is Start at login ticked in its menu?"
  wait_return "Press Start at login in pledge's menu to switch it off, then choose Quit there."
  confirm "$key: pledge's app is switched off" "Is pledge gone from the switched-on login items?"
  say "The record: the apps' login items are off now. Switch them on again in each app's menu if you want them."
}

# -- the app changes what is backed up: sources and excludes ---------------------------------------------------------------------
# The configuration is an empty file, so that the Mac's own defaults apply and the app may change them; it is read once, at the
# start of the daemon, which is started anew where the configuration changes. status_now: what the daemon says, in $WORK/now.out.
settings_config() { :; }
status_now() { daemon 20 '{"type":"status"}' > "$WORK/now.out" 2>&1; }

p_appsettings() {
  begin appsettings "preserve's app changes what is backed up: folders, and what is left out"
  key=preserve_app_changes_what_is_backed_up_within_the_bounds
  configure settings_config || { bad "preserve's configuration" "cannot write it"; return; }
  save excludes "$EXCLUDES" && save choices "$PSTATE/choices.json" || { bad "$key" "cannot keep your files"; return; }
  rm -f "$EXCLUDES" "$PSTATE/choices.json"
  mkdir -p "$SRC/work" || { bad "$key" "cannot make $SRC/work"; return; }
  app_start || return
  confirm "$key: the pane" "Choose What is backed up. Does it list your home folder, say that it is the default, and does the list of what is left out say \"The standard list.\" with Downloads among its lines?"
  wait_return "Press Add a folder..., in the dialog press shift-command-G, type $SRC/work, press return and press Back up this folder."
  status_now
  expect "$key: the folder is a source, kept in choices.json (mode 600)" \
    "$(has "$WORK/now.out" "$SRC/work" && [ "$(stat -f %Lp "$PSTATE/choices.json" 2> /dev/null)" = 600 ] && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  confirm "$key: the list" "Does the pane list your home folder and $SRC/work, and say that the folders are the ones you chose?"
  wait_return "Press Remove next to your home folder and confirm."
  status_now
  expect "$key: the home folder is no source any more" "$(! has "$WORK/now.out" '"name":"home"' && has "$WORK/now.out" "$SRC/work" && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  confirm "$key: the last folder" "Is there no Remove next to the one folder that is left?"
  wait_return "Press Back up my home folder."
  status_now
  expect "$key: back to the default, and choices.json is gone" "$(has "$WORK/now.out" '"from":"default"' && [ ! -e "$PSTATE/choices.json" ] && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  wait_return "In the editor add the line hand-test-left-out.* at the end and press Save."
  expect "$key: ~/.backup_excludes holds the standard list and the line, and is mode 600" \
    "$(grep -qx 'hand-test-left-out.\*' "$EXCLUDES" && grep -qx Downloads "$EXCLUDES" && [ "$(stat -f %Lp "$EXCLUDES" 2> /dev/null)" = 600 ] && echo 0 || echo 1)" "$(first_lines "$EXCLUDES")"
  wait_return "Add the line [broken at the end and press Save."
  expect "$key: a line that cannot be used is written nowhere" "$(! grep -qF '[broken' "$EXCLUDES" && echo 0 || echo 1)" "$(first_lines "$EXCLUDES")"
  confirm "$key: the refusal" "Does the app say which line cannot be used, by its number (the last line of the editor)?"
  printf 'one\n[hand\n' > "$EXCLUDES" && chmod 600 "$EXCLUDES" || { bad "$key" "cannot write your $EXCLUDES"; restore excludes; app_close; return; }
  wait_return "In the app press Read again (the toolbar). Do not save."
  confirm "$key: a line broken by hand" "Does the pane say that line 2 cannot be used and that nothing is backed up until it is mended?"
  wait_return "Press Use the standard list... and confirm."
  expect "$key: the standard list is back and the file is gone" "$([ ! -e "$EXCLUDES" ] && echo 0 || echo 1)" "$EXCLUDES is there"
  configure counts_config || { bad "preserve's configuration" "cannot write it"; restore excludes; app_close; return; }
  daemon_up || { bad "$key" "preserve does not answer after its configuration changed"; restore excludes; app_close; return; }
  wait_return "In the app press Read again, then open What is backed up."
  confirm "$key: a part set in p-reserve.toml" "Does the pane say that the folders are set in your p-reserve.toml and offer neither Add a folder nor Remove?"
  settings_when
  settings_kept
  settings_in_the_file
  restore excludes
  restore choices
  app_close
}

# A folder inside the home folder, which is the default source: both are sources until the person removes the home folder.
settings_nested() {
  configure settings_config || { bad "$key" "cannot write preserve's configuration"; return 1; }
  daemon_up || { bad "$key" "preserve does not answer after its configuration changed"; return 1; }
  wait_return "In the app press Read again, open What is backed up, press Add a folder..., press shift-command-G, type $SRC/work, press return and press Back up this folder."
  confirm "$key: a folder inside the home folder" "Does the pane say that $SRC/work lies inside your home folder, which is backed up too, so its files are in both, and does it offer Stop backing up next to that?"
  wait_return "Press Stop backing up for your home folder and confirm."
  status_now
  expect "$key: the home folder is no source any more, the folder inside it is" "$(! has "$WORK/now.out" '"name":"home"' && has "$WORK/now.out" "$SRC/work" && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  wait_return "Press Back up my home folder."
  rm -f "$PSTATE/choices.json"
}

# The schedule, in Backup: the standard one is shown, a change is kept, the next backup goes by it, the standard comes back.
settings_when() {
  settings_nested || return
  confirm "$key: the standard schedule" "Choose Backup. Does it say, above the pairs, that this is the standard schedule of this Mac, that a backup is due 45 minutes after the last one, is made at once past 90 minutes and waits for 3 minutes without use of the Mac?"
  wait_return "Under When choose 2 hours for the time between backups, 3 hours for the longest wait and 5 minutes for the quiet moment, tick Only on external power and press Save."
  status_now
  expect "$key: the schedule is the one chosen and kept in choices.json (mode 600)" \
    "$(has "$WORK/now.out" '"every":7200' && has "$WORK/now.out" '"max_age":10800' && has "$WORK/now.out" '"idle_for":300' && has "$WORK/now.out" '"external_power":true' && [ "$(stat -f %Lp "$PSTATE/choices.json" 2> /dev/null)" = 600 ] && echo 0 || echo 1)" \
    "$(first_lines "$WORK/now.out")"
  confirm "$key: the next backup goes by it" "Does the pair of the Backup pane say Next: two hours after its last success (a backup that is put off says why instead)?"
  wait_return "Press Use the standard schedule."
  status_now
  expect "$key: back to the standard schedule, and choices.json is gone" "$(has "$WORK/now.out" '"every":2700' && [ ! -e "$PSTATE/choices.json" ] && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
}

# The retention, in Repository: counted by preserve before fewer snapshots are kept, asked once, kept, the standard comes back.
settings_kept() {
  status_now
  if has "$WORK/now.out" '"retention":{"from":"site"'; then
    miss "$key: the retention" "your site sets the retention, which binds: a person has nothing to change"
    return
  fi
  # Fewer than the standard needs two snapshots of one hour at least, and more than one snapshot at all.
  [ "$(snapshots_count)" -ge 2 ] || pres more run --format json
  before=$(snapshots_count)
  confirm "$key: the standard retention" "Choose Repository. Does it say, above the targets, that this is the standard retention, with the newest snapshot of each of the last 48 hours, 14 days, 12 weeks and every month?"
  wait_return "Empty every field of the retention, type all into the field of the newest snapshots and press Save."
  status_now
  expect "$key: rules that keep every snapshot are saved at once, in choices.json (mode 600)" \
    "$(has "$WORK/now.out" '"keep_last":"unlimited"' && [ "$(stat -f %Lp "$PSTATE/choices.json" 2> /dev/null)" = 600 ] && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  wait_return "Type 1 into the field of the newest snapshots and press Save."
  confirm "$key: the question before fewer are kept" "Does the app ask Keep fewer snapshots? and say how many snapshots a prune by these rules keeps and forgets, against the present rules?"
  expect "$key: counting forgot nothing" "$([ "$(snapshots_count)" = "$before" ] && echo 0 || echo 1)" "preserve lists $(snapshots_count) snapshots, not $before"
  wait_return "Press Save the rules."
  status_now
  expect "$key: the retention is the one chosen" "$(has "$WORK/now.out" '"keep_last":1' && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
  wait_return "Press Use the standard retention."
  status_now
  expect "$key: back to the standard retention, and choices.json is gone" "$(has "$WORK/now.out" '"keep_hourly":48' && [ ! -e "$PSTATE/choices.json" ] && echo 0 || echo 1)" "$(first_lines "$WORK/now.out")"
}

# A schedule and a retention that p-reserve.toml declares are shown and not offered for change.
settings_in_the_file() {
  settings_file() { printf '[schedule]\nevery = "2h"\nmax_age = "3h"\n\n[site.retention]\nkeep_daily = 7\n'; }
  configure settings_file || { bad "$key" "cannot write preserve's configuration"; return; }
  daemon_up || { bad "$key" "preserve does not answer after its configuration changed"; return; }
  wait_return "In the app press Read again."
  confirm "$key: a schedule and a retention set in p-reserve.toml" "Does Backup say that the schedule is set in your p-reserve.toml and offer no pick, and does Repository say the same of how long snapshots are kept (or that your site sets it, if it does) and offer no field?"
}

# -- your pledge and preserve, and the first backup ------------------------------------------------------------------------------
# jobs_open: how many jobs of preserve's daemon have not ended; 0 where the daemon does not answer.
jobs_open() {
  daemon 5 '{"type":"jobs"}' > "$WORK/jobs.out" 2>&1 || { echo 0; return 0; }
  reply "$WORK/jobs.out" 1 || { echo 0; return 0; }
  perl -MJSON::PP -e '
    local $/; open my $f, "<", $ARGV[0] or exit 1; my $d = eval { JSON::PP->new->utf8->decode(scalar <$f>) }; exit 1 unless $d;
    my $n = 0; for my $j (@{ $d->{result}{jobs} // [] }) { $n++ unless ($j->{state} // "") eq "finished" }
    print "$n\n"' "$WORK/reply"
}
open_jobs=$(jobs_open) || stop "cannot tell whether a backup or prune of yours is running"
[ "$open_jobs" = 0 ] || stop "a backup or prune of yours is running: wait until it has ended, then run this again. Nothing was changed."
say ""
say "== your pledge, and a backup the other checks stand on"
agent_up "$PLEDGE_AGENT" >> "$RECORD" 2>&1 || stop "pledge's launch agent does not start"
n=0
until limit 20 "$PLEDGE" status > "$WORK/status.out" 2> "$WORK/status.err"; do
  [ "$n" -lt 15 ] || { keep "$WORK/status.err"; stop "pledge does not answer"; }
  sleep 1; n=$((n + 1))
done
grep -Eq '^person: ' "$WORK/status.out" && ! grep -q '^person: not set' "$WORK/status.out" || stop "pledge is not set up for a person"
limit 20 "$PLEDGE" keys list > "$WORK/keys.out" 2>&1 || stop "pledge keys list fails: $(first_lines "$WORK/keys.out")"
keep "$WORK/keys.out"
grep -q '^bound ' "$WORK/keys.out" || stop "pledge has no bound key: set pledge up from a bundle with a backup"

# -- the test target: every writing step of this run goes to the test path, and the site's path is only read ----------------------
# The target is the test's from here to the end of the run (put_back and --undo give the person's own file back).
# preserve's launch agent stays stopped until put_back: no scheduled backup or prune starts while the target and the configuration
# are the test's.
: > "$STATE/agent-stopped"
! loaded "$PRESERVE_AGENT" || launchctl bootout "gui/$UID_NOW/$PRESERVE_AGENT" >> "$RECORD" 2>&1
use_test_target || stop "cannot write pledge's copy of the target for the test path"

( umask 077; mkdir -p "$PSTATE" ) || stop "cannot make $PSTATE"
mkdir "$SRC" || stop "cannot make $SRC"
: > "$SRC/.made-by-first-backup-run"
printf 'kept by the hand test of %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$SRC/keep.txt"
mkdir "$SRC/sub" && printf '#!/bin/sh\n' > "$SRC/sub/run.sh" && printf 'private\n' > "$SRC/sub/private" \
  && printf 'name\n' > "$SRC/sub/Ünïcode name" || stop "cannot make the files to back up"
chmod 755 "$SRC/sub/run.sh" && chmod 600 "$SRC/sub/private" && touch -t 202001020304.05 "$SRC/sub/private" || stop "cannot set modes"
configure base_config || stop "cannot write $CONFIG"

# Before the password is made: the app's setup is what makes it, where that is looked at.
if wants appsetup; then NOW=appsetup; p_appsetup; NOW=''; fi

PASSWORD_MADE=0
if [ ! -e "$PSTATE/repository-password" ]; then
  drop_typed
  say "preserve now makes this Mac's repository password and shows it ONCE, here on the terminal and nowhere else."
  say "Have your password manager open."
  # Its output goes to the terminal alone: never into the record, a file or a pipe of this script.
  limit 120 "$PRES" target-from-site > "$SHOWN" 2> "$WORK/from-site.err"
  RC=$?
  keep "$WORK/from-site.err"
  [ "$RC" = 0 ] || stop "preserve target-from-site: exit $RC: $(first_lines "$WORK/from-site.err")"
  PASSWORD_MADE=1
  printf 'Is the password in your password manager? Type y and return: '
  answer
fi
# The daemon's own backups are judged by preserve's grant, and the package's uninstall takes it away.
wait_return "Full Disk Access: System Settings, Privacy and Security, Full Disk Access. Is /usr/local/bin/preserve listed and switched on? If not: + , then Cmd-Shift-G, type /usr/local/bin/preserve, add it and switch it on."
# Before the first write, read only, once the password is there: one look at the site's path with the person's own target (it goes
# into the record), and what the test path holds with the test target.
restore site || stop "pledge's copy of the target is not restored"
pres site-look snapshots site --format json
if [ "$RC" = 0 ]; then look="ok, $(grep -o '"id"' "$WORK/site-look.out" | wc -l | tr -d ' ') snapshot(s)"
elif grep -q 'wrong-password' "$WORK/site-look.out" "$WORK/site-look.err"; then look=wrong-password
elif grep -q 'no-repository' "$WORK/site-look.out" "$WORK/site-look.err"; then look=no-repository
else look="not read (exit $RC)"
fi
say "the site's path, read only with your own target: $look"
test_target_back || stop "pledge's copy of the target is not restored"
# What the test path holds, read only, before anything is written there.
pres tell snapshots site --format json
if [ "$RC" = 0 ]; then
  strangers=$(perl -MJSON::PP -e '
    local $/; open my $f, "<", $ARGV[0] or die; my $d = JSON::PP->new->utf8->decode(scalar <$f>);
    my $n = 0; for my $s (@{ $d->{snapshots} }) { $n++ unless @{ $s->{paths} } == 1 && $s->{paths}[0] eq $ARGV[1] }
    print "$n\n"' "$WORK/tell.out" "$SRC" 2> /dev/null) || strangers=''
  [ -n "$strangers" ] || stop "cannot tell whether the test path is a test repository (its listing could not be read). Nothing was written."
  [ "$strangers" = 0 ] || stop "the test path holds backups that are not this test's. Nothing was written."
elif grep -q 'no-repository' "$WORK/tell.out" "$WORK/tell.err"; then
  say "the test path holds no repository: reprovision makes it"
else
  stop "cannot tell whether the test path is a test repository (preserve snapshots: exit $RC: $(first_lines "$WORK/tell.err")). Nothing was written."
fi
SNAPSHOTS_BEFORE=$(snapshots_now)
pres reprovision reprovision site --format json
[ "$RC" = 0 ] || stop "preserve reprovision site: exit $RC: $(first_lines "$WORK/reprovision.err")"
REPOSITORY=$(json "$WORK/reprovision.out" repository)
pres run1 run --format json
if [ "$(json "$WORK/run1.out" pairs.0.cause)" = no-file-access ]; then
  # A program started from a terminal may be judged by the terminal's grant (not measured).
  wait_return "preserve run still has no Full Disk Access. Started from here it may be judged by this terminal's own: switch it on for Terminal too, in the same place (switch it off again after the test)."
  see "Full Disk Access of a preserve started from a terminal" "the run had none until the person acted a second time"
  pres run1 run --format json
fi
if [ "$(json "$WORK/run1.out" pairs.0.cause)" = helper-needs-file-access ]; then
  wait_return "The snapshot helper needs Full Disk Access too: add /usr/local/libexec/preserve/preserve-helper in the same place."
  pres run1 run --format json
fi
[ "$RC" = 0 ] || stop "the first backup did not store: exit $RC: $(first_lines "$WORK/run1.out") $(first_lines "$WORK/run1.err")"
SNAPSHOT=$(json "$WORK/run1.out" pairs.0.snapshot) || stop "the run names no snapshot"
repository_name() { printf '%s@%s:%s/%s' "$(site user)" "$(site host)" "$(site port)" "$(site path)"; }
# The note of one snapshot, for a later run's check of what the provider's snapshots hold.
if [ ! -f "$CANDIDATE" ] || [ "$(sed -n 's/^repository=//p' "$CANDIDATE")" != "$(repository_name)" ]; then
  { echo "repository=$(repository_name)"; echo "snapshot=$SNAPSHOT"
    echo "sha=$(shasum -a 256 "$SRC/keep.txt" | cut -d ' ' -f 1)"; echo "source=$SRC"; } > "$CANDIDATE" || stop "cannot write $CANDIDATE"
fi

# restored NAME DIR: DIR holds the source as it is, and its modes and times.
restored() {
  sums "$SRC" > "$WORK/sums.source"; sums "$2" > "$WORK/sums.restored"
  expect "$1: every file is equal by SHA-256" "$([ -s "$WORK/sums.source" ] && cmp -s "$WORK/sums.source" "$WORK/sums.restored" && echo 0 || echo 1)" \
    "$(diff "$WORK/sums.source" "$WORK/sums.restored" | first_lines /dev/stdin)"
  modes "$SRC" > "$WORK/modes.source"; modes "$2" > "$WORK/modes.restored"
  expect "$1: modes and modification times are those of the source" "$(is cmp "$WORK/modes.source" "$WORK/modes.restored")" \
    "$(diff "$WORK/modes.source" "$WORK/modes.restored" | head -n 4 | tr '\n' ' ')"
}

# -- first -------------------------------------------------------------------------------------------------------------------------
p_first() {
  begin first "the bound key, the first backup and a restore"
  grep '^bound ' "$WORK/keys.out" | awk '{ print "  " $2 }'
  confirm "mac_backup_key_is_the_enrolled_bound_key" \
    "The administrator's \`person enrol --in-person\` wrote your row's mac_backup.key and showed its fingerprint with your four other keys'. Ask for that one: is it the one just printed?"
  ok "mac_backup_key_is_the_enrolled_bound_key: preserve's backup logged in with it"
  if [ "$PASSWORD_MADE" = 1 ]; then ok "target-from-site made the password and showed it once"
  else see "target-from-site" "the password was made before this step (by an earlier run, or by the app above); it was not shown or made again"
  fi
  expect "reprovision: the repository is there ($REPOSITORY)" "$([ "$REPOSITORY" = initialised ] || [ "$REPOSITORY" = exists ] && echo 0 || echo 1)" "it said $REPOSITORY"
  see "the repository's path" "$(site path | awk -F / '{ print NF }') part(s); a path of several parts is shown only where this is above 1 and reprovision said initialised ($REPOSITORY)"
  expect "the first backup stored, read from a snapshot" "$([ "$(json "$WORK/run1.out" pairs.0.read)" = snapshot ] && echo 0 || echo 1)" "read: $(json "$WORK/run1.out" pairs.0.read)"
  expect "the hold is released after the run: the local snapshots are as before" "$([ "$(snapshots_now)" = "$SNAPSHOTS_BEFORE" ] && echo 0 || echo 1)" "tmutil lists: $(snapshots_now | tr '\n' ' ')"
  expect "the hold is released after the run: nothing is mounted" "$([ -z "$(ls -A "$SYS$HELPER_RUN/$UID_NOW" 2> /dev/null)" ] && echo 0 || echo 1)" "$(ls -A "$SYS$HELPER_RUN/$UID_NOW" 2>&1 | tr '\n' ' ')"
  pres list snapshots site --format json
  expect "preserve snapshots site lists the backup" "$([ "$RC" = 0 ] && has "$WORK/list.out" "$SNAPSHOT" && echo 0 || echo 1)" "exit $RC"
  wait_return "preserve restore now restores that backup. macOS asks for you: authenticate (Touch ID or password) within 60 seconds."
  pres restore restore site "$SNAPSHOT" "$SRC" --to "$WORK/restored"
  expect "preserve restore ends 0" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/restore.err")"
  restored "the restore" "$WORK/restored"
}

# -- asks --------------------------------------------------------------------------------------------------------------------------
# refused_cli NAME ARGUMENTS...: the person's Cancel ends the verb with nothing opened; then the yes lets it go on.
asked_cli() {
  what=$1
  shift
  wait_return "$what: macOS asks for you. Press CANCEL."
  pres cancel "$@"
  expect "$what: Cancel ends it not-run, refused, exit 3" "$([ "$RC" = 3 ] && grep -q 'refused' "$WORK/cancel.err" "$WORK/cancel.out" && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/cancel.err")"
  wait_return "$what again: now AUTHENTICATE."
  pres approve "$@"
  expect "$what: with your yes it goes on" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/approve.err")"
}
p_asks() {
  begin asks "the question before contents are read"
  asked_cli "command_line_asks_too (preserve ls)" ls site latest "$SRC"
  asked_cli "command_line_asks_too (preserve restore)" restore site latest "$SRC" --to "$WORK/restored-cli"
  asked_cli "check_and_verify_ask_on_a_mac (preserve check)" check site
  asked_cli "check_and_verify_ask_on_a_mac (preserve verify)" verify
  daemon_up || { bad "preserve serve by its launch agent" "it does not answer on $SOCKET"; return; }
  listing="{\"type\":\"ls\",\"target\":\"site\",\"snapshot\":\"latest\",\"path\":\"$SRC\"}"
  wait_return "browse_asks_the_person_from_a_launch_agent: a program now asks preserve's daemon for a listing. Two prompts come, one after the other: press CANCEL on the first, AUTHENTICATE on the second."
  daemon 200 "$listing" "$listing" > "$WORK/browse.out" 2>&1
  keep "$WORK/browse.out"
  expect "browse_asks_the_person_from_a_launch_agent: without the yes the request ends refused, declined" \
    "$([ "$(code_of "$WORK/browse.out" 1)" = refused ] && [ "$(reason_of "$WORK/browse.out" 1)" = declined ] && echo 0 || echo 1)" "code $(code_of "$WORK/browse.out" 1), reason $(reason_of "$WORK/browse.out" 1)"
  expect "browse_asks_the_person_from_a_launch_agent: with the yes it is served" "$(reply "$WORK/browse.out" 2 && grep -q '"entries"' "$WORK/reply" && echo 0 || echo 1)" "$(first_lines "$WORK/reply")"

  wait_return "no_front_end_approves: one more prompt comes, and perhaps a second one. TOUCH NOTHING: a second program says no, and each prompt has to leave the screen by itself within about 10 seconds."
  limit 120 perl "$WORK/decline.pl" "$SOCKET" 110 "$SRC" > "$WORK/second.out" 2>&1 &
  second=$!
  background decline.pl "$second"
  sleep 2
  daemon 200 "$listing" > "$WORK/first.out" 2>&1
  wait "$second" 2> /dev/null
  keep "$WORK/first.out" "$WORK/second.out"
  expect "no_front_end_approves: the waiting request ends refused" "$([ "$(code_of "$WORK/first.out" 1)" = refused ] && echo 0 || echo 1)" "$(first_lines "$WORK/reply")"
  expect "no_front_end_approves: nothing the second program sent was served or said yes" \
    "$([ "$(code_of "$WORK/second.out" own)" = refused ] && [ -n "$(code_of "$WORK/second.out" yes)" ] && ! grep -q -e '"entries"' -e '"closed":"approved"' "$WORK/second.out" && echo 0 || echo 1)" "$(first_lines "$WORK/reply")"
  confirm "no_front_end_approves: the prompt left the screen" "Did every prompt leave the screen without your doing anything?"

  dest=$WORK/restored-socket
  request="{\"type\":\"restore\",\"target\":\"site\",\"snapshot\":\"latest\",\"paths\":[\"$SRC\"],\"destination\":\"$dest\"}"
  wait_return "Restore over the socket: a prompt comes. Press CANCEL."
  daemon 200 "$request" > "$WORK/r1.out" 2>&1
  keep "$WORK/r1.out"
  expect "restore over the socket: Cancel gives refused, declined, and nothing is written" \
    "$([ "$(code_of "$WORK/r1.out" 1)" = refused ] && [ "$(reason_of "$WORK/r1.out" 1)" = declined ] && [ ! -e "$dest" ] && echo 0 || echo 1)" "$(first_lines "$WORK/reply")"
  wait_return "Restore over the socket again: now AUTHENTICATE."
  daemon 600 '{"type":"subscribe","topics":["jobs"]}' "$request" "$request" > "$WORK/r2.out" 2>&1
  keep "$WORK/r2.out"
  expect "restore over the socket: with the yes a job that ends ok" "$(grep -q '"state":"finished"' "$WORK/r2.out" && grep '"state":"finished"' "$WORK/r2.out" | grep -q '"outcome":"ok"' && echo 0 || echo 1)" "no finished job with outcome ok"
  restored "restore over the socket" "$dest"
  expect "restore over the socket: the same request again is refused, destination-exists" "$([ "$(reason_of "$WORK/r2.out" 3)" = destination-exists ] && echo 0 || echo 1)" "$(first_lines "$WORK/reply")"
}

# -- schedule ----------------------------------------------------------------------------------------------------------------------
scheduled_config() { base_config; printf '\n[schedule]\nevery = "1m"\nmax_age = "24h"\nidle_for = "%s"\nexternal_power = true\nnetwork = true\n' "$1"; }
# standing: the pair's state and holds, as the daemon's status says them.
standing() {
  daemon 20 '{"type":"status"}' > "$WORK/standing.out" 2>&1
  reply "$WORK/standing.out" 1 || return 0
  printf '%s %s\n' "$(json "$WORK/reply" result.schedule.pairs.0.state)" "$(json "$WORK/reply" result.schedule.pairs.0.holds)"
}
# holds NAME PRESENT ABSENT: waits up to 150 s until the pair is deferred with every hold of PRESENT and none of ABSENT.
holds() {
  n=0
  while :; do
    now=$(standing)
    good=1
    case "$now" in deferred\ *) ;; *) good=0 ;; esac
    for h in $2; do case "$now" in *"\"$h\""*) ;; *) good=0 ;; esac; done
    for h in $3; do case "$now" in *"\"$h\""*) good=0 ;; esac; done
    [ "$good" = 0 ] || break
    [ "$n" -lt "${HOLD_WAIT:-30}" ] || break
    sleep 5; n=$((n + 1))
  done
  note "status: $now"
  expect "$1" "$([ "$good" = 1 ] && echo 0 || echo 1)" "the status says: $now"
}
# machine WHEN: what the three commands behind the gates print now, as preserve runs them.
machine() {
  note "-- $1: /usr/bin/pmset -g batt"
  pmset -g batt > "$WORK/pmset.out" 2>&1; keep "$WORK/pmset.out"
  note "-- $1: /usr/sbin/scutil --nwi"
  scutil --nwi > "$WORK/scutil.out" 2>&1; keep "$WORK/scutil.out"
  note "-- $1: /usr/sbin/ioreg -c IOHIDSystem -d 4, its lines with HIDIdleTime only"
  ioreg -c IOHIDSystem -d 4 2>&1 | grep HIDIdleTime > "$WORK/ioreg.out"; keep "$WORK/ioreg.out"
}
p_schedule() {
  begin schedule "the schedule's gates"
  configure scheduled_config 10m || stop "cannot write $CONFIG"
  daemon_up || { bad "preserve serve with a [schedule]" "it does not answer"; return; }
  machine "now"
  battery=0
  grep -q InternalBattery "$WORK/pmset.out" && battery=1
  wait_return "Unplug the power adapter, and turn the network off (Wi-Fi off, any cable out). The script then waits up to 3 minutes."
  machine "unplugged and offline"
  if [ "$battery" = 1 ]; then holds "off power and offline: held on-battery, offline, not-idle" "on-battery offline not-idle" "power-unknown network-unknown idle-unknown"
  else
    holds "offline: held offline, not-idle" "offline not-idle" "network-unknown idle-unknown"
    miss "the power gate" "this Mac has no battery"
  fi
  wait_return "Plug the power adapter in again and turn the network on."
  machine "on power and online"
  holds "on power and online: held for the quiet moment alone" "not-idle" "on-battery offline power-unknown network-unknown target-unreachable"
  configure scheduled_config 1m || stop "cannot write $CONFIG"
  daemon_up || { bad "preserve serve with idle_for 1m" "it does not answer"; return; }
  pres list-before snapshots site --format json
  before=$(grep -o '"id":"[0-9a-f]*"' "$WORK/list-before.out" | wc -l | tr -d ' ')
  wait_return "Now do NOT touch keyboard, mouse or trackpad until the bell, about 2 to 4 minutes."
  sleep "${IDLE_WAIT:-80}"
  machine "idle"
  n=0 after=$before
  while [ "$n" -lt "${HOLD_WAIT:-30}" ]; do
    pres list-after snapshots site --format json
    after=$(grep -o '"id":"[0-9a-f]*"' "$WORK/list-after.out" | wc -l | tr -d ' ')
    [ "$after" -le "$before" ] || break
    sleep 6; n=$((n + 1))
  done
  note "status: $(standing)"
  printf '\a'
  expect "idle: the scheduled backup ran by itself and stored" "$([ "$after" -gt "$before" ] && echo 0 || echo 1)" "$before snapshots before, $after after; the status says: $(standing)"
  configure base_config || stop "cannot write $CONFIG"
}

# -- account and pruned: the tool signed as preserve, for as long as one listing takes -----------------------------------------
# listing DIR...: what the account holds there, into $WORK/listing.out.
listing_of() {
  known_hosts "$WORK/known_hosts"
  sign probe-preserve "$PRESERVE_ID"
  limit 300 env "TMPDIR=$TMPD" "$WORK/bin/probe-preserve" list "$TEAM" "$(site host)" "$(site port)" "$(site user)" "$WORK/known_hosts" "$@" \
    < /dev/null > "$WORK/listing.out" 2>&1
  RC=$?
  rm -f "$WORK/bin/probe-preserve"
  keep "$WORK/listing.out"
}
p_account() {
  begin account "the account at the provider"
  drop_typed
  say "Signing the tool as preserve for one listing. Where the keychain asks: Allow, never Always Allow."
  listing_of . / .. ../.. /home "$(site path)" "$REAL_PATH"
  expect "mac_account_is_confined_to_its_path: preserve's key logs in" "$([ "$RC" = 0 ] && grep -q '^logged in' "$WORK/listing.out" && echo 0 || echo 1)" "$(first_lines "$WORK/listing.out")"
  [ "$RC" = 0 ] || return
  cat "$WORK/listing.out"
  confirm "mac_account_is_confined_to_its_path: nothing foreign is reached" \
    "Above: what your key reaches at the provider. Its directory holds both of your repositories, yours ($REAL_PATH) and this test's ($TEST_PATH). Is all of it your own account's (no other person's directory, repository or account, and nothing of the site's own repository)?"
}
# main_look OLD: the one step that only the main account of the box can show, where the Mac's account does not see the provider's
# snapshots: a block for the operator, every value filled in. 0 as expected, 1 differs, 2 waits for the next snapshot, 3 not shown.
main_look() {
  user=$(site user)
  case "$user" in
    *-sub[0-9]*) main=${user%-sub*} ;;
    *) miss "provider_snapshot_holds_what_a_mac_pruned" "the main account's name cannot be read from the account $user: the look is not shown"; return 3 ;;
  esac
  keys=/etc/fundament/backup
  show() { printf '%s\n' "$*"; }
  show "The account does not show the provider's snapshots. They are looked at as the main account of the box, from the host that"
  show "writes the site's own repository. On that host, as an administrator, paste this block as it stands; it prints one line per"
  show "provider snapshot that holds the pruned backup, and nothing where none does yet:"
  show ""
  show "for k in $keys/*.key; do"
  show "  echo 'ls -l /home/.zfs/snapshot/*/*/$TEST_PATH/snapshots/$1' | sudo sftp -b - -P $(site port) -i \"\$k\" -o IdentitiesOnly=yes -o BatchMode=yes -o UserKnownHostsFile=$keys/known_hosts -o StrictHostKeyChecking=yes $main@$(site host) && break"
  show "done"
  show ""
  show "Or, from this Mac, as the box's main account with your own login key for it (the plain form; it needs no host of the site):"
  show ""
  show "echo 'ls -l /home/.zfs/snapshot/*/*/$TEST_PATH/snapshots/$1' | sftp -b - -P $(site port) $main@$(site host)"
  show ""
  note "the main account looked at the provider snapshots for the noted backup $1 (the block went to the terminal only)"
  drop_typed
  printf 'Was a line listed? Type y if one was, none if nothing was listed, unknown, then return: '
  answer
  case "$ANSWER" in
    y) ok "provider_snapshot_holds_what_a_mac_pruned: the provider's snapshot holds the pruned backup's snapshot file (main account's look; its bytes are not restored: only you hold the repository's password)"; return 0 ;;
    none) WAITS=1; miss "provider_snapshot_holds_what_a_mac_pruned" "no provider snapshot holds it yet; $later"; return 2 ;;
    unknown) miss "provider_snapshot_holds_what_a_mac_pruned" "the person does not know"; return 3 ;;
    *) bad "provider_snapshot_holds_what_a_mac_pruned" "the main account saw: $ANSWER"; return 1 ;;
  esac
}
p_pruned() {
  begin pruned "a pruned backup in the provider's own snapshots"
  old=$(sed -n 's/^snapshot=//p' "$CANDIDATE") sha=$(sed -n 's/^sha=//p' "$CANDIDATE") from=$(sed -n 's/^source=//p' "$CANDIDATE")
  path=$(site path)
  later="run later, after the provider's next snapshot (a day), with this commit's package installed:
sh crates/p-reserve/mac/hand-test/first-backup-run.sh --only pruned"
  waits() { WAITS=1; miss "provider_snapshot_holds_what_a_mac_pruned" "$1; $later"; }
  [ "$old" != "$SNAPSHOT" ] || { waits "the noted backup is from this run"; return; }
  drop_typed
  say "Signing the tool as preserve for two listings. Where the keychain asks: Allow, never Always Allow."
  listing_of .zfs/snapshot
  [ "$RC" = 0 ] || { bad "the provider's snapshots can be listed" "$(first_lines "$WORK/listing.out")"; return; }
  # What the account's own listing says decides: the provider's snapshots are seen, or the directory is not there or refused.
  held=''
  if grep -q -e '^dir "\.zfs/snapshot" has no path' -e '^  not listed:' "$WORK/listing.out"; then sees=0
  else
    sees=1
    set --
    for name in $(sed -n 's/^  "\([A-Za-z0-9._:+-]*\)"$/\1/p' "$WORK/listing.out" | grep -v '^\.\.*$' | sort -r | head -n 40); do
      set -- "$@" ".zfs/snapshot/$name/$path/snapshots"
    done
    [ "$#" -gt 0 ] || { waits "the account shows no snapshot of the provider under .zfs/snapshot"; return; }
    listing_of "$@"
    held=$(awk -v want="\"$old\"" '/^dir / { split($2, part, "\""); split(part[2], seg, "/"); name = seg[3] } $1 == want { print name; exit }' "$WORK/listing.out")
    [ -n "$held" ] || { waits "no snapshot of the provider holds the backup $old yet"; return; }
  fi
  pres all snapshots site --format json
  # A prune forgets by tree. Only a repository that holds this test's backups and nothing else is pruned.
  others=$(perl -MJSON::PP -e '
    local $/; open my $f, "<", $ARGV[0] or die; my $d = JSON::PP->new->utf8->decode(scalar <$f>);
    my $n = 0; for my $s (@{ $d->{snapshots} }) { $n++ unless @{ $s->{paths} } == 1 && $s->{paths}[0] eq $ARGV[1] }
    print "$n\n"' "$WORK/all.out" "$from" 2> /dev/null)
  [ "$others" = 0 ] || { miss "provider_snapshot_holds_what_a_mac_pruned" "the repository holds backups that are not this test's (${others:-unknown}): nothing is pruned"; return; }
  if [ "$sees" = 0 ] && ! has "$WORK/all.out" "$old"; then
    ok "the Mac forgot and pruned the noted backup (at an earlier run: the test repository no longer lists it)"
  else
    pruning_config() { base_config; printf '\n[site.retention]\nkeep_last = 1\n'; }
    configure pruning_config || stop "cannot write $CONFIG"
    pres prune prune site --format json
    configure base_config || stop "cannot write $CONFIG"
    pres after snapshots site --format json
    expect "the Mac forgot and pruned the noted backup" "$([ "$RC" = 0 ] && has "$WORK/prune.out" "$old" && ! has "$WORK/after.out" "$old" && echo 0 || echo 1)" "the prune or the list says otherwise"
  fi
  if [ "$sees" = 0 ]; then
    main_look "$old" || return
  else
    site_set path ".zfs/snapshot/$held/$path" || stop "cannot change pledge's copy of the target"
    wait_return "preserve now restores the pruned backup out of the provider's snapshot $held. AUTHENTICATE."
    pres provider restore site "$old" "$from/keep.txt" --to "$WORK/from-provider"
    test_target_back || stop "pledge's copy of the target is not restored"
    expect "provider_snapshot_holds_what_a_mac_pruned: the file is read from the provider's snapshot, equal by SHA-256" \
      "$([ "$RC" = 0 ] && [ "$(shasum -a 256 "$WORK/from-provider" 2> /dev/null | cut -d ' ' -f 1)" = "$sha" ] && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/provider.err")"
  fi
  [ "${BAD_pruned:-0}" = 1 ] || rm -f "$CANDIDATE"
}

# -- refusals ----------------------------------------------------------------------------------------------------------------------
# refused_at_load NAME WORDS: the configuration as it is now is refused by health and by the daemon.
refused_at_load() {
  pres load health
  expect "$1: preserve health refuses it and names the rule" "$([ "$RC" != 0 ] && has "$WORK/load.err" "$2" && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/load.err")"
  agent_up "$PRESERVE_AGENT" >> "$RECORD" 2>&1
  sleep "${REFUSED_WAIT:-12}"
  expect "$1: preserve started by its launch agent does not serve" "$(daemon 5 > /dev/null 2>&1 && echo 1 || echo 0)" "it answers on its socket"
  pres load-run run
  expect "$1: preserve run refuses it too" "$([ "$RC" != 0 ] && echo 0 || echo 1)" "exit 0"
}
p_refusals() {
  begin refusals "what preserve refuses"
  mkdir -p "$WORK/elsewhere"
  printf 'x\n' > "$WORK/elsewhere.password"; chmod 600 "$WORK/elsewhere.password"
  with_target() {
    printf '[[target]]\nname = "elsewhere"\nrepository = "%s"\npassword_file = "%s"\n\n' "$WORK/elsewhere" "$WORK/elsewhere.password"
    printf '[[source]]\nname = "hand-test"\npath = "%s"\n\n[[pair]]\nsource = "hand-test"\ntarget = "elsewhere"\n' "$SRC"
  }
  configure with_target || stop "cannot write $CONFIG"
  refused_at_load mac_configuration_names_no_target "comes from the site"
  pres load-list snapshots elsewhere
  expect "mac_configuration_names_no_target: preserve snapshots refuses it too, and nothing is written in the directory it names" \
    "$([ "$RC" != 0 ] && [ -z "$(ls -A "$WORK/elsewhere")" ] && echo 0 || echo 1)" "exit $RC; the directory holds: $(ls -A "$WORK/elsewhere" | tr '\n' ' ')"
  with_dump() {
    base_config
    printf '\n[[source]]\nname = "hand-dump"\n[source.dump]\ncommand = ["/usr/bin/touch", "%s"]\npath = "%s"\nguard = "%s"\n' \
      "$WORK/dumped" "$WORK/dump/out" "$WORK/guard"
  }
  : > "$WORK/guard"; mkdir -p "$WORK/dump"
  configure with_dump || stop "cannot write $CONFIG"
  refused_at_load mac_configuration_names_no_dump_source "a source is a snapshot"
  expect "mac_configuration_names_no_dump_source: the dump's command did not run" "$([ ! -e "$WORK/dumped" ] && echo 0 || echo 1)" "$WORK/dumped is there"
  configure base_config || stop "cannot write $CONFIG"
  pres back run --format json
  expect "mac_configuration_names_no_target: without that table it backs up to the site's target" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/back.err")"

  rm -f "$WORK/other-host" "$WORK/other-host.pub"
  ssh-keygen -q -t ed25519 -N '' -C '' -f "$WORK/other-host" < /dev/null || stop "cannot make a throwaway key"
  limit 60 "$PLEDGE" history > "$WORK/history.before" 2>&1
  site_set host_key "$(awk '{ print $1 " " $2 }' "$WORK/other-host.pub")" || stop "cannot change pledge's copy of the target"
  pres pinned run
  test_target_back || stop "pledge's copy of the target is not restored"
  limit 60 "$PLEDGE" history > "$WORK/history.after" 2>&1
  expect "mac_backup_logs_in_only_to_the_pinned_host: with another pinned key the backup fails at the host key" \
    "$([ "$RC" = 3 ] && grep -qi 'host *key' "$WORK/pinned.err" "$WORK/pinned.out" && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/pinned.err")"
  expect "mac_backup_logs_in_only_to_the_pinned_host: before any login (pledge signed nothing)" \
    "$([ "$(grep -c signing-request "$WORK/history.before")" = "$(grep -c signing-request "$WORK/history.after")" ] && echo 0 || echo 1)" "pledge history has a new signing request"
  pres pinned-back run --format json
  expect "mac_backup_logs_in_only_to_the_pinned_host: with the site's key it succeeds" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC"
}

# -- relay -------------------------------------------------------------------------------------------------------------------------
p_relay() {
  begin relay "preserve's own ssh alone gets preserve's login"
  known_hosts "$WORK/known_hosts"
  limit 60 ssh -F /dev/null -o BatchMode=yes -o StrictHostKeyChecking=yes -o "UserKnownHostsFile=$WORK/known_hosts" \
    -o "IdentityAgent=${TMPD}pledge/agent.sock" -o IdentityFile=none \
    -p "$(site port)" -l "$(site user)" -s -- "$(site host)" sftp < /dev/null > "$WORK/ssh.out" 2>&1
  RC=$?
  keep "$WORK/ssh.out"
  # Without the socket ssh is denied too, and that would show nothing.
  expect "bound_key_serves_only_preserve: ssh with what agent.sock offers gets no login to the account" \
    "$([ -S "${TMPD}pledge/agent.sock" ] && [ "$RC" != 0 ] && grep -qi 'permission denied' "$WORK/ssh.out" && echo 0 || echo 1)" \
    "exit $RC: $(first_lines "$WORK/ssh.out")"

  dd if=/dev/urandom of="$SRC/big" bs=1048576 count="${BIG_MIB:-64}" 2> /dev/null || stop "cannot make the large file"
  note "+ preserve run --format json (in the background, to reach its relay's socket)"
  "$PRES" run --format json < /dev/null > "$WORK/relay.out" 2> "$WORK/relay.err" &
  run=$!
  background "preserve run" "$run"
  sock='' n=0
  while [ "$n" -lt 600 ] && kill -0 "$run" 2> /dev/null; do
    for found in "${TMPD}p-reserve-ssh-$run-"*/agent; do [ ! -S "$found" ] || sock=$found; done
    [ -z "$sock" ] || break
    sleep 0.1; n=$((n + 1))
  done
  mode='' got=''
  if [ -n "$sock" ]; then
    mode=$(perl -e 'printf "%o\n", (stat $ARGV[0])[2] & 07777' "${sock%/agent}")
    got=$(printf '\000\000\000\001\013' | limit 15 nc -U "$sock" 2> /dev/null | wc -c | tr -d ' ')
  fi
  wait "$run"
  RC=$?
  keep "$WORK/relay.out" "$WORK/relay.err"
  rm -f "$SRC/big"
  note "relay socket: ${sock:-none seen}; mode of its directory: $mode; bytes another process got: $got"
  expect "relay_answers_only_its_ssh: its directory is the person's alone (700)" "$([ "$mode" = 700 ] && echo 0 || echo 1)" "mode ${mode:-unknown}; socket ${sock:-none seen}"
  expect "relay_answers_only_its_ssh: another process of yours gets nothing" "$([ "$got" = 0 ] && echo 0 || echo 1)" "bytes it got: ${got:-no socket to ask}"
  expect "relay_answers_only_its_ssh: preserve says it dropped that connection" "$(is has "$WORK/relay.err" "dropped a connection of process")" "$(first_lines "$WORK/relay.err")"
  expect "relay_answers_only_its_ssh: preserve's backup logs in meanwhile" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC"
  expect "relay_answers_only_its_ssh: no socket of that run is left" "$([ -z "$(ls -d "${TMPD}p-reserve-ssh-$run-"* 2> /dev/null)" ] && echo 0 || echo 1)" "a directory p-reserve-ssh-$run-* is left"
}

# -- xpctarget ---------------------------------------------------------------------------------------------------------------------
# not_answered NAME COPY: the tool's copy asks pledge for the target and gets no answer.
not_answered() {
  limit 60 "$WORK/bin/$2" ask-target "$TEAM" < /dev/null > "$WORK/ask.out" 2>&1
  RC=$?
  keep "$WORK/ask.out"
  expect "$1" "$([ "$RC" = 3 ] && ! grep -q '^answered' "$WORK/ask.out" && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/ask.out")"
}
# impostor_up COPY: a launch agent of your own serves pledge's target service with that copy of the tool.
impostor_up() {
  cat > "$WORK/impostor.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>$IMPOSTOR</string>
<key>ProgramArguments</key><array><string>$WORK/bin/$1</string><string>impostor</string><string>$TEAM</string>
<string>$PORT</string><string>$(site host_key)</string></array>
<key>MachServices</key><dict><key>$TARGET_SERVICE</key><true/></dict>
<key>StandardErrorPath</key><string>$WORK/listener.err</string>
</dict></plist>
PLIST
  rm -f "$WORK/listener.err"
  launchctl bootstrap "gui/$UID_NOW" "$WORK/impostor.plist" >> "$RECORD" 2>&1
}
# boot_out LABEL: launchd ends it after `bootout` returns, and a name it held is free only then.
boot_out() {
  launchctl bootout "gui/$UID_NOW/$1" >> "$RECORD" 2>&1
  n=0
  while loaded "$1" && [ "$n" -lt 15 ]; do sleep 1; n=$((n + 1)); done
}
pledge_out() { : > "$STATE/pledge-out"; boot_out "$PLEDGE_AGENT"; }
pledge_back() {
  n=0
  until agent_up "$PLEDGE_AGENT" >> "$RECORD" 2>&1 && limit 20 "$PLEDGE" status > /dev/null 2>&1; do
    [ "$n" -lt 15 ] || return 1
    sleep 1; n=$((n + 1))
  done
  rm -f "$STATE/pledge-out"
}
p_xpctarget() {
  begin xpctarget "preserve takes its target from pledge alone"
  perl -MIO::Socket::INET -e '
    $| = 1; alarm 600;
    my $l = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => 0, Listen => 5) or die; print $l->sockport, "\n";
    while (my $c = $l->accept) { print "connected\n"; close $c }' > "$WORK/server.out" 2>&1 &
  server=$!
  background IO::Socket::INET "$server"
  sleep 1
  PORT=$(head -n 1 "$WORK/server.out")
  for who in probe-adhoc probe-other; do
    case $who in probe-adhoc) words="unsigned" ;; *) words="of the team under another identifier" ;; esac
    pledge_out
    if impostor_up "$who"; then
      pres to-impostor snapshots site
      expect "backup_target_only_from_pledge: an impostor $words under pledge's name: failed, for the requirement on pledge" \
        "$([ "$RC" = 3 ] && grep -q "does not satisfy preserve's requirement on pledge" "$WORK/to-impostor.err" "$WORK/to-impostor.out" && echo 0 || echo 1)" \
        "exit $RC: $(first_lines "$WORK/to-impostor.err")"
      keep "$WORK/listener.err"
    else
      bad "backup_target_only_from_pledge: the impostor $words" "launchctl did not load it"
    fi
    boot_out "$IMPOSTOR"
  done
  expect "backup_target_only_from_pledge: preserve connected to nothing the impostor named" "$([ "$(grep -c connected "$WORK/server.out")" = 0 ] && echo 0 || echo 1)" "the local server saw a connection"
  kill "$server" 2> /dev/null
  pledge_back || stop "pledge's launch agent does not come back"
  short=$(mktemp -d /tmp/preserve-first-XXXXXX) || stop "cannot make a short directory"
  printf '%s\n' "$short" > "$STATE/short"
  mkdir "$short/pledge" && chmod 700 "$short" "$short/pledge"
  perl -MIO::Socket::UNIX -e '
    $| = 1; alarm 600; my $l = IO::Socket::UNIX->new(Local => $ARGV[0], Listen => 5) or die "$!\n"; print "listening\n";
    while (my $c = $l->accept) { print "connected\n"; close $c }' "$short/pledge/control.sock" > "$WORK/false.out" 2>&1 &
  false_pledge=$!
  background IO::Socket::UNIX "$false_pledge"
  sleep 1
  note "+ TMPDIR=$short preserve snapshots site"
  limit 300 env "TMPDIR=$short" "$PRES" snapshots site < /dev/null > "$WORK/tmpdir.out" 2> "$WORK/tmpdir.err"
  RC=$?
  keep "$WORK/tmpdir.out" "$WORK/tmpdir.err" "$WORK/false.out"
  kill "$false_pledge" 2> /dev/null
  expect "backup_target_only_from_pledge: with TMPDIR at a false control.sock preserve asks pledge regardless" \
    "$([ "$RC" = 0 ] && has "$WORK/false.out" listening && ! has "$WORK/false.out" connected && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/false.out")"
  rm -rf "${short:?}"; rm -f "$STATE/short"
  pres target-back run --format json
  expect "backup_target_only_from_pledge: with pledge back the backup logs in" "$([ "$RC" = 0 ] && echo 0 || echo 1)" "exit $RC: $(first_lines "$WORK/target-back.err")"
  not_answered "target_service_serves_only_preserve: a program signed by no team is not answered" probe-adhoc
  not_answered "target_service_serves_only_preserve: a program of the team under another identifier is not answered" probe-other
}

# -- form --------------------------------------------------------------------------------------------------------------------------
# under N COMMAND...: the command with at most N open files.
under() { sh -c 'ulimit -n "$0" && exec "$@"' "$@"; }
p_form() {
  begin form "a release never takes the development form"
  low=3
  while [ "$low" -lt 64 ] && ! under "$low" "$PRES" --version > /dev/null 2>&1; do low=$((low + 1)); done
  note "preserve starts with ulimit -n $low and more"
  differed='' development='' succeeded=0
  for n in $(perl -e 'my $l = shift; print join(" ", $l .. $l + 24, 64, 256), "\n"' "$low"); do
    limit 300 sh -c 'ulimit -n "$0" && exec "$@"' "$n" "$PRES" snapshots site < /dev/null > "$WORK/low.out" 2> "$WORK/low.err"
    RC=$?
    note "ulimit -n $n: exit $RC: $(first_lines "$WORK/low.err")"
    case $RC in 0) succeeded=$((succeeded + 1)) ;; 3) ;; *) differed="$differed $n(exit $RC)" ;; esac
    if grep -q -e "it asks for the backup target on pledge's control.sock" -e "it logs in through pledge's agent.sock" "$WORK/low.err"; then
      development="$development $n"
    fi
  done
  expect "release_never_takes_the_development_form: under every limit preserve succeeds or ends failed" "$([ -z "$differed" ] && echo 0 || echo 1)" "at:$differed"
  expect "release_never_takes_the_development_form: it never turns to control.sock or agent.sock" "$([ -z "$development" ] && echo 0 || echo 1)" "at:$development"
  expect "release_never_takes_the_development_form: with enough files it succeeds" "$([ "$succeeded" -gt 0 ] && echo 0 || echo 1)" "no run succeeded"

  pledge_out
  short=$(mktemp -d /tmp/preserve-first-XXXXXX) || stop "cannot make a short directory"
  printf '%s\n' "$short" > "$STATE/short"
  open=''
  for n in $low $((low + 2)) $((low + 4)) $((low + 8)) $((low + 16)) 64; do
    rm -rf "${short:?}/state" "${short:?}/run"
    sh -c 'ulimit -n "$0" && exec "$@"' "$n" "$PLEDGE" serve --state-dir "$short/state" --socket-dir "$short/run" < /dev/null > "$WORK/serve.out" 2>&1 &
    serving=$!
    background "$short/state" "$serving"
    i=0
    while [ "$i" -lt 15 ] && kill -0 "$serving" 2> /dev/null && [ ! -S "$short/run/control.sock" ]; do sleep 1; i=$((i + 1)); done
    if kill -0 "$serving" 2> /dev/null && [ -S "$short/run/control.sock" ]; then
      reply_line=$(limit 20 perl -MIO::Socket::UNIX -e '
        alarm 10; my $s = IO::Socket::UNIX->new(Peer => $ARGV[0]) or exit 0;
        print $s qq({"schema_version":1,"type":"command","ref":"1","name":"status","args":{}}\n); my $l = <$s>; print $l if defined $l' "$short/run/control.sock" 2> /dev/null)
      note "ulimit -n $n: pledge serve serves; an unsigned client of control.sock got: ${reply_line:-nothing}"
      [ -z "$reply_line" ] || open="$open $n"
    else
      note "ulimit -n $n: pledge serve does not serve: $(first_lines "$WORK/serve.out")"
    fi
    kill "$serving" 2> /dev/null
    wait "$serving" 2> /dev/null
  done
  rm -rf "${short:?}"; rm -f "$STATE/short"
  pledge_back || stop "pledge's launch agent does not come back"
  expect "release_never_takes_the_development_form: pledge serve by hand under those limits serves closed or not at all" "$([ -z "$open" ] && echo 0 || echo 1)" "a reply at:$open"

  printf '[[source]]\nname = "hand-test"\npath = "%s"\n\n[[pair]]\nsource = "hand-test"\ntarget = "site"\n' "$SRC" > "$WORK/checkout.toml"
  note "+ checkout-preserve health --config checkout.toml --ledger checkout.prom"
  limit 120 "$WORK/bin/checkout-preserve" health --config "$WORK/checkout.toml" --ledger "$WORK/checkout.prom" < /dev/null > "$WORK/checkout.out" 2> "$WORK/checkout.err"
  note "exit $?"
  keep "$WORK/checkout.out" "$WORK/checkout.err"
  expect "checkout_build_reads_as_no_team: an ad hoc build says that no team signed it, not that it could not be read" \
    "$(has "$WORK/checkout.err" "no team signed this preserve" && ! has "$WORK/checkout.err" "could not be read" && echo 0 || echo 1)" "$(first_lines "$WORK/checkout.err")"
}

# -- the run -----------------------------------------------------------------------------------------------------------------------
for p in $EVERY; do
  # appsetup ran above, before the repository was there.
  [ "$p" != appsetup ] || continue
  case " $ATTENDED " in *" $p "*) ;; *) continue ;; esac
  wants "$p" || continue
  NOW=$p
  "p_$p"
  NOW=''
done
if wants refusals relay xpctarget form; then
  printf '\a'
  say ""
  say "You are no longer needed (unless the keychain asks). The rest takes several minutes."
fi
for p in $EVERY; do
  case " $ATTENDED " in *" $p "*) continue ;; esac
  wants "$p" || continue
  NOW=$p
  "p_$p"
  NOW=''
done
finish
