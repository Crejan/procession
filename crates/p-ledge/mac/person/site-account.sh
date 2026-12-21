#!/bin/sh
# One site per macOS account: the Mac side of moving a person's site 1 from the daily account (account A, an administrator)
# to a new standard account (account B), so that account A can serve a second site. The person's hand script: each
# subcommand checks what must hold first, compares what each command prints with what it expects, stops at the first
# difference with nothing half-made (a trap undoes its own steps, also on Ctrl-C), writes one log, and ends with one RESULT
# line. Where a person must act next, it prints the ONE next command whole, with the account to type it in.
# crates/p-ledge/doc/a-site-per-account-on-a-mac.md is the page: the form, the order, the one step that cannot be undone.
# On a Mac, in Terminal of the account named in the table (not over ssh), with the package of a release installed (this
# script calls /usr/local/bin/pledge and never needs the checkout to be at that release's commit):
#
#   account A  sh crates/p-ledge/mac/person/site-account.sh check --other B
#   account A  sh crates/p-ledge/mac/person/site-account.sh hold-launchd [--other B] [--undo]
#   account A  sh crates/p-ledge/mac/person/site-account.sh hand-over --to B BUNDLE
#   account B  sh /Users/Shared/pledge-hand-over-B/site-account.sh setup --from A --sha256 HEX    (hand-over prints it whole)
#   account B  sh /Users/Shared/pledge-hand-over-B/site-account.sh confirm                       (after the site's converge)
#   account A  sh crates/p-ledge/mac/person/site-account.sh retire-old --other B [--undo]
#   account A  sh crates/p-ledge/mac/person/site-account.sh pause-other B
#
# A and B are the accounts' short names; the script holds no site name, login or domain. The site's own part (the
# invitation and bundle, the enrolment, the converge, the bound key's line) is the site's hand script, which reads the
# enrolment file from the hand-back directory below.
#
# WHAT EACH ONE DOES
#   check         reads only. Every pledge serve on this Mac with its account, start and whether by hand or without a
#                 terminal (launchd); the installed release; this account's state by member names and the site config.json
#                 names (that one field only); the package's serve service; account B (exists, standard, home mode, session);
#                 owner and mode of /usr/local, /usr/local/bin, /usr/local/libexec, /usr/local/libexec/pledge and the
#                 pledge program (root, no write for group or other: else account A could replace what B's agents run
#                 without sudo); both homes; FileVault and, if you agree once, `sudo fdesetup list` (names only). It prints
#                 every difference it finds, not only the first (it changes nothing), and the next step.
#   hold-launchd  the package's pledge serve leaves this account's launchd (bootout), so that a crash of the serve you run
#                 by hand cannot hand the state to the package's serve. Needs a serve of this account that is not launchd's.
#                 --undo loads it again.
#   hand-over     makes /Users/Shared/pledge-hand-over-B (owner A, 0755), copies the bundle and this script there, prints the
#                 sha256 of both and the one command to type in account B.
#   setup         in account B. Refuses an administrator account, a state that is not empty, and a hand-over directory or
#                 bundle not owned by A or writable by group or other. Prints the bundle's sha256 for comparison with A's
#                 screen, runs `pledge setup` (the one-time code is typed at pledge's own prompt; this script never reads,
#                 echoes or logs it), checks the keys, prints the fingerprints large on the screen only, and makes
#                 /Users/Shared/pledge-hand-back-B (owner B, 0755) with the enrolment file in it.
#   confirm       in account B, after the site's converge: waits up to 3 minutes for pledge to be connected to the broker with
#                 certificates, writes `confirm` into the hand-back directory, prints the one command for account A.
#   retire-old    in account A, after the serve you ran by hand has been ended: needs B's confirm; bootout, the move of the
#                 whole state directory to a name with the date, bootstrap, and a check that the serve now runs on an empty
#                 state. The moved directory holds private keys of the release before as files: deleting it is your own
#                 later step. --undo moves the state back with the serve stopped.
#   pause-other   in account A: checks that account B has no session and no pledge serve runs on this Mac (the hand session
#                 refuses while any does). There is no resume: B's next login is it.
#
# WHAT IT CHANGES: launchd's registration of the package's serve in the account that runs it (hold-launchd, retire-old),
# the account's state directory (retire-old: a move), the two directories in /Users/Shared, a copy of the bundle in
# ~/Downloads of account B, and its own log. It never runs sudo except the one `sudo fdesetup list` of check, after your yes,
# and it drops sudo's timestamp after it (sudo -k). It reads no secret, prints no value of a key and no content of a file other
# than the one field and the fingerprints named above.
#
# WHAT IT CANNOT SHOW: whether the root of this Mac (account A through sudo) is honest; a swap by someone who holds both
# the one-time code and the bundle; that the keys are in the Secure Enclave. The sha256 of the script, which A prints, finds a
# damaged or another copy; a copy that someone with write access made would not check it.
#
# Log: ~/procession-archives/site-account/<UTC time>-<subcommand>.log (0600), one per run, its path the last line but one.
# Exit code: 0 the result line says so; 1 a check or step differed or the run was stopped; 2 it could not start.
set -u
umask 077
LC_ALL=C
export LC_ALL
unset CDPATH
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH

PLEDGE=/usr/local/bin/pledge
LABEL=de.c-it-work.procession.pledge.serve
PLIST=/Library/LaunchAgents/$LABEL.plist
SHARED=/Users/Shared
CONFIRM_SECONDS=180
SERVE_SECONDS=40

usage() {
  cat <<'USAGE'
usage, on a Mac, in Terminal of the account named (read the head of this script first):
  account A  sh crates/p-ledge/mac/person/site-account.sh check --other B
  account A  sh crates/p-ledge/mac/person/site-account.sh hold-launchd [--other B] [--undo]
  account A  sh crates/p-ledge/mac/person/site-account.sh hand-over --to B BUNDLE
  account B  sh /Users/Shared/pledge-hand-over-B/site-account.sh setup --from A --sha256 HEX
  account B  sh /Users/Shared/pledge-hand-over-B/site-account.sh confirm
  account A  sh crates/p-ledge/mac/person/site-account.sh retire-old --other B [--undo]
  account A  sh crates/p-ledge/mac/person/site-account.sh pause-other B
Each ends with one RESULT line; the log's path is the line before it.
USAGE
}

# -- the run's record and its end ----------------------------------------------------------------------------------------------
LOG=''
WORK=''
ENDED=0
FINAL=''
CLEANUP=''

say() {
  printf '%s\n' "$*"
  [ -z "$LOG" ] || printf '%s\n' "$*" >> "$LOG"
}
# screen only: what must not stand in a log or in a directory another account can write to.
say_screen() { printf '%s\n' "$*"; }

refuse() {
  echo "STOP: $*" >&2
  echo "RESULT: not started: $*"
  ENDED=1
  exit 2
}

# finish CODE TEXT: the one RESULT line, after the undo of what this run made half.
finish() {
  code=$1
  shift
  if [ "$code" != 0 ] && [ -n "$CLEANUP" ]; then
    say "undoing what this run made: $CLEANUP"
    "$CLEANUP"
    CLEANUP=''
  fi
  ENDED=1
  FINAL=$*
  [ -z "$LOG" ] || say "log: $LOG"
  if [ "$code" = 0 ]; then say "RESULT: $FINAL"; else say "RESULT: stopped: $FINAL"; fi
  [ -z "$WORK" ] || rm -rf -- "${WORK:?}"
  WORK=''
  exit "$code"
}
stop() {
  say "STOP: $*"
  finish 1 "$*"
}
on_signal() {
  say ''
  say "interrupted"
  finish 1 "interrupted by the person (Ctrl-C or a signal)"
}
on_exit() {
  if [ "$ENDED" = 0 ]; then
    ENDED=1
    if [ -n "$CLEANUP" ]; then
      "$CLEANUP"
      CLEANUP=''
    fi
    [ -z "$WORK" ] || rm -rf -- "${WORK:?}"
    echo "RESULT: stopped: the script ended without its own result line (a command it relies on failed): see $LOG"
  fi
}
trap on_signal INT TERM HUP
trap on_exit EXIT

# -- small tools ---------------------------------------------------------------------------------------------------------------
valid_name() {
  case "$1" in '' | -* | .* | *[!A-Za-z0-9._-]*) return 1 ;; esac
  [ "${#1}" -le 31 ]
}
owner_of() { stat -f %Su -- "$1" 2> /dev/null; }
mode_of() { stat -f %Lp -- "$1" 2> /dev/null; }
sha_of() { shasum -a 256 -- "$1" 2> /dev/null | awk '{ print $1 }'; }
# no_group_other_write PATH: the mode string has no w for group (6th character) or other (9th).
no_group_other_write() {
  s=$(stat -f %Sp -- "$1" 2> /dev/null) || return 1
  [ "$(printf '%s' "$s" | cut -c6)" = - ] && [ "$(printf '%s' "$s" | cut -c9)" = - ]
}
now_utc() { date -u +%Y%m%dT%H%M%SZ; }
in_front() { [ "$(stat -f %Su /dev/console 2> /dev/null)" = "$ME" ]; }
account_exists() { dscl . -read "/Users/$1" UniqueID > /dev/null 2>&1; }
is_admin() { id -Gn "$1" 2> /dev/null | tr ' ' '\n' | grep -qx admin; }
home_of() { dscl . -read "/Users/$1" NFSHomeDirectory 2> /dev/null | awk '{ print $2; exit }'; }
# has_session ACCOUNT: a loginwindow process of that account, which a graphical session has.
# (ps prints a user name cut to 8 characters, so the accounts are compared by their numeric uid.)
has_session() { ps -axo uid=,comm= | awk -v u="$(id -u "$1")" '$1 == u && $2 ~ /loginwindow$/ { found = 1 } END { exit !found }'; }
# serves: one line a running `pledge serve`: pid, parent, uid, terminal, start (five words), then the command.
serves() {
  ps -axo pid=,ppid=,uid=,tty=,lstart=,command= | awk '$10 ~ /\/pledge$/ && $11 == "serve" { print }'
}
# serve_user LINE: the account's name of a line of serves.
serve_user() { id -un "$(echo "$1" | awk '{ print $3 }')" 2> /dev/null || echo "uid $(echo "$1" | awk '{ print $3 }')"; }
serve_text() {
  echo "$1" | awk '{ how = ($4 == "??") ? "by launchd or without a terminal" : "by hand (terminal " $4 ")";
                    printf "pledge serve %s since %s %s %s %s %s, %s", $1, $5, $6, $7, $8, $9, how }'
}
# loaded: the package's serve is in this account's launchd.
loaded() { launchctl print "gui/$UID_N/$LABEL" > "$WORK/launchctl.out" 2>&1; }
launchd_pid() { awk '$1 == "pid" && $2 == "=" { print $3; exit }' "$WORK/launchctl.out"; }

need_terminal() {
  [ -t 0 ] && [ -t 1 ] || refuse "this needs a terminal (not a pipe, not ssh): run it in Terminal of the account named"
}

# -- what must hold before anything is written -----------------------------------------------------------------------------------
SUB=${1:-}
case "$SUB" in
  -h | --help) usage; ENDED=1; exit 0 ;;
  '') usage; ENDED=1; exit 2 ;;
  check | hold-launchd | hand-over | setup | confirm | retire-old | pause-other) shift ;;
  *) refuse "no such subcommand: $SUB (sh crates/p-ledge/mac/person/site-account.sh --help)" ;;
esac

OTHER='' UNDO=0 BUNDLE='' FROM='' SHA=''
case "$SUB" in
  check | retire-old)
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --other) [ "$#" -ge 2 ] || refuse "--other takes an account name"; OTHER=$2; shift 2 ;;
        --undo) [ "$SUB" = retire-old ] || refuse "check takes no --undo"; UNDO=1; shift ;;
        *) refuse "$SUB takes only --other B$([ "$SUB" = retire-old ] && echo ' and --undo')" ;;
      esac
    done
    [ -n "$OTHER" ] || refuse "$SUB needs --other B (the short name of the second account)" ;;
  hold-launchd)
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --undo) UNDO=1; shift ;;
        --other) [ "$#" -ge 2 ] || refuse "--other takes an account name"; OTHER=$2; shift 2 ;;
        *) refuse "hold-launchd takes only --undo and --other B" ;;
      esac
    done ;;
  hand-over)
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --to) [ "$#" -ge 2 ] || refuse "--to takes an account name"; OTHER=$2; shift 2 ;;
        -*) refuse "hand-over takes --to B and the bundle's path" ;;
        *) [ -z "$BUNDLE" ] || refuse "hand-over takes one bundle"; BUNDLE=$1; shift ;;
      esac
    done
    [ -n "$OTHER" ] && [ -n "$BUNDLE" ] || refuse "hand-over needs --to B and the bundle's path" ;;
  setup)
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --from) [ "$#" -ge 2 ] || refuse "--from takes an account name"; FROM=$2; shift 2 ;;
        --sha256) [ "$#" -ge 2 ] || refuse "--sha256 takes the script's digest"; SHA=$2; shift 2 ;;
        *) refuse "setup takes only --from A and --sha256 HEX" ;;
      esac
    done
    [ -n "$FROM" ] && [ -n "$SHA" ] || refuse "setup needs --from A and --sha256 HEX: the line hand-over printed has both" ;;
  confirm)
    [ "$#" = 0 ] || refuse "confirm takes no argument" ;;
  pause-other)
    [ "$#" = 1 ] || refuse "pause-other takes the short name of account B"
    OTHER=$1 ;;
esac
for name in "$OTHER" "$FROM"; do
  [ -z "$name" ] || valid_name "$name" || refuse "'$name' is no account's short name (letters, digits, . _ -)"
done

[ -z "${CLAUDECODE:-}" ] || refuse "this is an agent session (CLAUDECODE is set): this is the person's, in their own terminal"
[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
case "${HOME:-}" in /*) ;; *) refuse "HOME is not set" ;; esac
[ -d "$HOME" ] || refuse "HOME is not a directory"
for tool in stat dscl id ps awk sed grep cut tr ls date mkdir chmod cp mv rm mktemp shasum cmp launchctl sort head tail cat basename dirname pwd sleep uname wc; do
  command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
done
[ -x "$PLEDGE" ] || refuse "$PLEDGE is not there: the package of a release is not installed"
ME=$(id -un)
UID_N=$(id -u)
STATE="$HOME/Library/Application Support/pledge"
STATE_NAME='Library/Application Support/pledge'
HOMEDIR=$HOME
SELF_DIR=$(cd "$(dirname "$0")" && pwd -P) || refuse "cannot find this script"
SELF=$SELF_DIR/$(basename "$0")
[ -n "$OTHER" ] && [ "$OTHER" = "$ME" ] && refuse "account B is the account you are in ($ME): name the other one"
[ -n "$FROM" ] && [ "$FROM" = "$ME" ] && refuse "--from names the account you are in ($ME): name account A"

LOGDIR=$HOME/procession-archives/site-account
mkdir -p "$LOGDIR" || refuse "cannot make $LOGDIR"
chmod 700 "$LOGDIR" || refuse "cannot set the mode of $LOGDIR"
LOG=$LOGDIR/$(now_utc)-$SUB.log
: > "$LOG" || refuse "cannot write $LOG"
chmod 600 "$LOG" || refuse "cannot set the mode of $LOG"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/site-account.XXXXXX") || refuse "cannot make a temporary directory"
say "site-account $SUB, account $ME, $(date -u '+%Y-%m-%d %H:%M:%S') UTC"

# -- each subcommand ------------------------------------------------------------------------------------------------------------

# state_members: the names of what lies in this account's state directory (names only).
state_members() { ls -A "$STATE" 2> /dev/null | tr '\n' ' '; }
# config_site: the one field of config.json that names the site.
config_site() {
  [ -f "$STATE/config.json" ] || return 0
  grep -m1 '"site"' "$STATE/config.json" 2> /dev/null | sed -e 's/^[^:]*:[[:space:]]*"\([^"]*\)".*$/\1/'
}
# state_is_empty: nothing a first setup would be refused for: no person or broker in config.json, no own-keys.json, no keys, no vpn.
state_is_empty() {
  [ ! -e "$STATE/own-keys.json" ] || return 1
  [ ! -e "$STATE/vpn" ] || return 1
  if [ -d "$STATE/keys" ] && [ -n "$(ls -A "$STATE/keys" 2> /dev/null)" ]; then return 1; fi
  if [ -f "$STATE/config.json" ]; then
    [ "$(tr -d ' \n\t\r' < "$STATE/config.json")" = '{}' ] || return 1
  fi
  return 0
}

cmd_check() {
  stops=0
  differ() {
    say "STOP: $*"
    stops=$((stops + 1))
  }
  B=$OTHER
  # 1. every pledge serve on this Mac
  serves > "$WORK/serves"
  if [ -s "$WORK/serves" ]; then
    while IFS= read -r line; do
      who=$(serve_user "$line")
      say "check: account $who: $(serve_text "$line")"
    done < "$WORK/serves"
  else
    say "check: no pledge serve runs on this Mac"
  fi
  # 2. the installed release
  rel=$("$PLEDGE" --version 2> /dev/null | head -1)
  case "$rel" in
    pledge\ *) say "check: installed: $rel" ;;
    *) differ "$PLEDGE --version says '$rel', not a line that starts with 'pledge '" ;;
  esac
  # 3. this account's state
  if [ ! -d "$STATE" ]; then
    say "check: account $ME: state: none (no $STATE_NAME)"
  else
    say "check: account $ME: state members: $(state_members)"
    site=$(config_site)
    if [ -e "$STATE/own-keys.json" ]; then
      say "check: account $ME: state of a release's pledge (own-keys.json there), naming site ${site:-none}"
    elif [ -n "$site" ]; then
      say "check: account $ME: state of a release before own-keys.json, naming site $site"
    else
      say "check: account $ME: state names no site"
    fi
  fi
  # 4. the package's serve service in this account
  if loaded; then
    say "check: account $ME: the package's serve service: $(grep -E '^[[:space:]]*(state|pid|last exit code) =' "$WORK/launchctl.out" | sed -e 's/^[[:space:]]*//' | tr '\n' ';')"
  else
    say "check: account $ME: the package's serve service: not loaded ($(head -1 "$WORK/launchctl.out"))"
  fi
  # 5. account B
  b_state=none
  if ! account_exists "$B"; then
    say "check: account $B: does not exist yet"
  else
    b_state=there
    if is_admin "$B"; then differ "account $B is a member of group admin: it must be a standard account (System Settings, Users & Groups)"; else say "check: account $B: standard"; fi
    bhome=$(home_of "$B")
    if [ -z "$bhome" ] || [ ! -d "$bhome" ]; then
      say "check: account $B: no home yet (it is made at the first login)"
    else
      bm=$(mode_of "$bhome")
      if [ "$bm" = 700 ]; then say "check: account $B: home $bhome mode 700"; else differ "account $B: home $bhome has mode $bm, expected 700: in account $B, in Terminal, type: chmod 700 \"\$HOME\""; fi
    fi
    if has_session "$B"; then say "check: account $B: has a session"; else say "check: account $B: no session"; fi
  fi
  am=$(mode_of "$HOMEDIR")
  if [ "$am" = 700 ]; then say "check: account $ME: home $HOMEDIR mode 700"; else differ "account $ME: home $HOMEDIR has mode $am, expected 700: in account $ME, in Terminal, type: chmod 700 \"\$HOME\""; fi
  # 6. what account B's agents run: root's, not writable by A
  for p in /usr/local /usr/local/bin /usr/local/libexec /usr/local/libexec/pledge "$PLEDGE"; do
    if [ ! -e "$p" ]; then differ "$p is not there"; continue; fi
    o=$(owner_of "$p")
    s=$(stat -f %Sp -- "$p" 2> /dev/null)
    if [ -L "$p" ]; then differ "$p is a link: expected the package's own file"; continue; fi
    if [ "$o" = root ] && no_group_other_write "$p"; then
      say "check: $p: owner root, mode $s"
    else
      differ "$p: owner $o, mode $s: expected root and no write for group or other, since account $ME could replace what account $B's agents run without sudo"
    fi
  done
  # 7. who can unlock the disk
  fv=$(fdesetup status 2> /dev/null | head -1)
  say "check: FileVault: ${fv:-not read}"
  case "$fv" in
    *"is On"*)
      need_terminal
      printf 'Read which accounts can unlock the disk with `sudo fdesetup list` (sudo asks for your password; nothing else is run with sudo)? Type y and return, anything else skips it: '
      ans=''
      read -r ans < /dev/tty || ans=''
      if [ "$ans" = y ]; then
        if sudo fdesetup list > "$WORK/fv.out" 2> "$WORK/fv.err"; then
          say "check: FileVault: accounts that can unlock: $(cut -d, -f1 < "$WORK/fv.out" | tr '\n' ' ')"
        else
          say "check: FileVault: accounts that can unlock: not read (sudo or fdesetup refused)"
        fi
        sudo -k
      else
        say "check: FileVault: accounts that can unlock: not read (you skipped it)"
      fi ;;
  esac
  # 8. the end
  if [ "$stops" -gt 0 ]; then finish 1 "check: $stops difference(s) above; nothing was changed"; fi
  if [ "$b_state" = none ]; then
    say "check: next: in account $ME, System Settings, Users & Groups, Add User: New Account Standard, Account Name $B; then run this check again"
    finish 0 "check: no difference; account $B does not exist yet"
  fi
  hand=0
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    [ "$(echo "$line" | awk '{ print $3 }')" = "$UID_N" ] || continue
    [ "$(echo "$line" | awk '{ print $4 }')" = '??' ] || hand=$((hand + 1))
  done < "$WORK/serves"
  if loaded && [ "$hand" -ge 1 ]; then
    say "check: next: sh $SELF hold-launchd"
  else
    n=$(ls -1 "$HOME/Downloads"/*.pledge 2> /dev/null | wc -l | tr -d ' ')
    if [ "$n" = 1 ]; then
      f=$(ls -1 "$HOME/Downloads"/*.pledge)
      say "check: next: sh $SELF hand-over --to $B \"$f\""
    elif [ "$n" = 0 ]; then
      say "check: next: the site's bundle (a file *.pledge) in $HOME/Downloads, then run this check again"
    else
      f=$(ls -t "$HOME/Downloads"/*.pledge | head -1)
      say "check: $n files *.pledge are in $HOME/Downloads; the newest is the one named next"
      say "check: next: sh $SELF hand-over --to $B \"$f\""
    fi
  fi
  finish 0 "check: no difference; account $B is ready for the next step"
}

# --- hold-launchd ---
HELD=0
undo_hold() {
  if [ "$HELD" = 1 ]; then
    launchctl bootstrap "gui/$UID_N" "$PLIST" > /dev/null 2>&1
    HELD=0
  fi
}
cmd_hold_launchd() {
  in_front || stop "account $ME is not the one in front of the screen: switch to it"
  [ -f "$PLIST" ] || stop "$PLIST is not there"
  if [ "$UNDO" = 1 ]; then
    if loaded; then finish 0 "hold-launchd --undo: the package's pledge serve is loaded already"; fi
    out=$(launchctl bootstrap "gui/$UID_N" "$PLIST" 2>&1)
    [ -z "$out" ] || stop "launchctl bootstrap printed: $out (expected no output)"
    loaded || stop "after the bootstrap launchctl print does not find the service"
    finish 0 "hold-launchd --undo: the package's pledge serve is loaded again"
  fi
  if ! loaded; then finish 0 "hold-launchd: the package's pledge serve is out of this session already; the serve by hand keeps the state"; fi
  lpid=$(launchd_pid)
  serves | awk -v u="$UID_N" -v lp="${lpid:-none}" '$3 == u && $1 != lp { print }' > "$WORK/hand"
  [ -s "$WORK/hand" ] || stop "no pledge serve of account $ME runs besides the package's: booting the package's out would stop the approvals (end of this account's serve: see check)"
  say "hold-launchd: the serve that stays: $(serve_text "$(head -1 "$WORK/hand")")"
  HELD=1
  CLEANUP=undo_hold
  out=$(launchctl bootout "gui/$UID_N/$LABEL" 2>&1)
  [ -z "$out" ] || stop "launchctl bootout printed: $out (expected no output)"
  if loaded; then stop "after the bootout launchctl print still finds the service"; fi
  grep -q 'Could not find service' "$WORK/launchctl.out" || stop "after the bootout launchctl print says '$(head -1 "$WORK/launchctl.out")', expected 'Could not find service'"
  CLEANUP=''
  HELD=0
  say "hold-launchd: undo with: sh $SELF hold-launchd --undo"
  say "hold-launchd: next: the site makes a new invitation for you (the site's own hand script); when its bundle is in $HOME/Downloads:"
  if [ -n "$OTHER" ]; then
    say "sh $SELF check --other $OTHER"
  else
    say "type the check again, as you typed it first (it names account B and prints the next command whole)"
  fi
  finish 0 "hold-launchd: the package's pledge serve is out of this session; the serve by hand keeps the state"
}

# --- hand-over ---
HO=''
undo_hand_over() {
  if [ -n "$HO" ] && [ -d "$HO" ]; then rm -rf -- "${HO:?}"; fi
  HO=''
}
cmd_hand_over() {
  B=$OTHER
  in_front || stop "account $ME is not the one in front of the screen: switch to it"
  account_exists "$B" || stop "account $B does not exist"
  ! is_admin "$B" || stop "account $B is a member of group admin: it must be a standard account"
  [ -f "$BUNDLE" ] && [ ! -L "$BUNDLE" ] && [ -r "$BUNDLE" ] || stop "$BUNDLE is not a readable file (and no link)"
  case "$BUNDLE" in *.pledge) ;; *) stop "$BUNDLE is no file *.pledge" ;; esac
  dir=$SHARED/pledge-hand-over-$B
  if [ -e "$dir" ] || [ -L "$dir" ]; then
    stop "$dir is there already, from an earlier run: if account $B has not used it, remove it with: rm -r $dir"
  fi
  rel=$("$PLEDGE" --version 2> /dev/null | head -1)
  case "$rel" in pledge\ *) ;; *) stop "$PLEDGE --version says '$rel'" ;; esac
  HO=$dir
  CLEANUP=undo_hand_over
  mkdir "$dir" || stop "cannot make $dir"
  chmod 755 "$dir" || stop "cannot set the mode of $dir"
  [ "$(owner_of "$dir")" = "$ME" ] && [ "$(mode_of "$dir")" = 755 ] || stop "$dir is not owner $ME mode 755 after it was made"
  name=$(basename "$BUNDLE")
  cp "$BUNDLE" "$dir/$name" && cp "$SELF" "$dir/site-account.sh" || stop "cannot copy into $dir"
  printf '%s\n' "$rel" > "$dir/release" || stop "cannot write $dir/release"
  printf '%s\n' "$SELF" > "$dir/a-script" || stop "cannot write $dir/a-script"
  chmod 644 "$dir/$name" "$dir/site-account.sh" "$dir/release" "$dir/a-script" || stop "cannot set the modes in $dir"
  cmp -s "$BUNDLE" "$dir/$name" && cmp -s "$SELF" "$dir/site-account.sh" || stop "a copy in $dir differs from its source"
  bsha=$(sha_of "$dir/$name")
  ssha=$(sha_of "$dir/site-account.sh")
  [ -n "$bsha" ] && [ -n "$ssha" ] || stop "shasum printed nothing"
  CLEANUP=''
  say "hand-over: $name sha256 $bsha"
  say "hand-over: site-account.sh sha256 $ssha"
  say "hand-over: $rel"
  say ''
  say "Now switch to account $B (the name in the menu bar, then $B), open Terminal and type:"
  say "sh $dir/site-account.sh setup --from $ME --sha256 $ssha"
  say "It shows the bundle's sha256 again: it must be $bsha."
  finish 0 "hand-over: $name and the script are in $dir for account $B"
}

# --- setup ---
SETUP_ANY=0 COPY='' HB='' HB_MADE=0 KEYS_MADE=0
retire_lines() {
  if "$PLEDGE" keys list > "$WORK/keys.out" 2> /dev/null; then
    awk '/^(shared|bound|confirmed|automatic|delegation|connection) / { fp = $2; next }
         /^        / && fp != "" { if ($0 !~ /not-own/) print fp; fp = "" }' "$WORK/keys.out"
  fi
}
undo_setup() {
  [ -z "$COPY" ] || rm -f -- "${COPY:?}"
  COPY=''
  if [ "$HB_MADE" = 1 ] && [ -n "$HB" ]; then rm -rf -- "${HB:?}"; HB_MADE=0; fi
  if [ "$KEYS_MADE" = 1 ]; then
    left=$(retire_lines)
    if [ -n "$left" ]; then
      say "This run stopped after pledge made its keys. They stay in this account until you retire them (each asks for a touch); before the next try, type one line for each:"
      echo "$left" | while IFS= read -r fp; do say "$PLEDGE keys retire $fp"; done
    else
      say "pledge lists no key of its own in this account now (or does not answer): nothing to retire"
    fi
  fi
}
cmd_setup() {
  A=$FROM
  need_terminal
  in_front || stop "account $ME is not the one in front of the screen: this is typed in account $ME's own Terminal"
  ! is_admin "$ME" || stop "account $ME is a member of group admin: this runs in the standard account only"
  [ "$(owner_of "$HOMEDIR")" = "$ME" ] && [ "$(mode_of "$HOMEDIR")" = 700 ] || stop "home $HOMEDIR is not owner $ME mode 700: type: chmod 700 \"\$HOME\""
  account_exists "$A" || stop "account $A does not exist"
  ho=$SHARED/pledge-hand-over-$ME
  [ -d "$ho" ] && [ ! -L "$ho" ] || stop "$ho is not there (or is a link): account $A makes it with hand-over --to $ME"
  [ "$(owner_of "$ho")" = "$A" ] || stop "$ho is not owned by $A"
  no_group_other_write "$ho" || stop "$ho is writable by group or other"
  for f in site-account.sh release a-script; do
    [ -f "$ho/$f" ] && [ ! -L "$ho/$f" ] && [ "$(owner_of "$ho/$f")" = "$A" ] && no_group_other_write "$ho/$f" || stop "$ho/$f is missing, a link, not owned by $A, or writable by group or other"
  done
  [ "$(sha_of "$ho/site-account.sh")" = "$SHA" ] || stop "the sha256 of $ho/site-account.sh is not the one account $A printed: another copy of the script"
  [ "$(sha_of "$SELF")" = "$SHA" ] || stop "this script ($SELF) is not the copy account $A printed: run the one in $ho"
  ls -1 "$ho"/*.pledge > "$WORK/bundles" 2> /dev/null
  [ "$(wc -l < "$WORK/bundles" | tr -d ' ')" = 1 ] || stop "$ho must hold exactly one bundle (*.pledge)"
  bundle=$(cat "$WORK/bundles")
  [ -f "$bundle" ] && [ ! -L "$bundle" ] && [ "$(owner_of "$bundle")" = "$A" ] && no_group_other_write "$bundle" || stop "$bundle is a link, not owned by $A, or writable by group or other"
  [ -x "$PLEDGE" ] || stop "$PLEDGE is not there"
  want=$(cat "$ho/release")
  have=$("$PLEDGE" --version 2> /dev/null | head -1)
  [ "$have" = "$want" ] || stop "the installed pledge says '$have'; account $A's says '$want': the same release on both"
  loaded || stop "the package's serve is not loaded in account $ME: log out of account $ME and in again, then type the line again"
  grep -Eq '^[[:space:]]*state = running$' "$WORK/launchctl.out" || stop "the package's serve in account $ME is not running: $(grep -E '^[[:space:]]*(state|last exit code) =' "$WORK/launchctl.out" | sed -e 's/^[[:space:]]*//' | tr '\n' ';')"
  "$PLEDGE" status > "$WORK/status.out" 2>&1 || stop "pledge status does not answer in account $ME: $(head -1 "$WORK/status.out")"
  grep -q '^person: not set$' "$WORK/status.out" || stop "pledge in account $ME is set up already (pledge status does not say 'person: not set'): this is a first setup only"
  state_is_empty || stop "the state directory of account $ME is not empty (members: $(state_members)): a first setup only"
  HB=$SHARED/pledge-hand-back-$ME
  [ ! -e "$HB" ] && [ ! -L "$HB" ] || stop "$HB is there already: remove it with: rm -r $HB"
  mkdir -p "$HOME/Downloads" || stop "cannot make $HOME/Downloads"
  name=$(basename "$bundle")
  COPY=$HOME/Downloads/$name
  [ ! -e "$COPY" ] || { COPY=''; stop "$HOME/Downloads/$name is there already: move it away"; }
  bsha=$(sha_of "$bundle")
  say ''
  say "The bundle $name has the sha256:"
  say_screen "    $bsha"
  say "Account $A printed a line 'hand-over: $name sha256 ...' on ITS screen. Look at it again there if you need to."
  printf 'Is it the same? Type y and return; anything else stops: '
  ans=''
  read -r ans < /dev/tty || ans=''
  [ "$ans" = y ] || stop "the sha256 was not confirmed"
  CLEANUP=undo_setup
  cp "$bundle" "$COPY" || stop "cannot copy the bundle to $COPY"
  chmod 600 "$COPY" || stop "cannot set the mode of $COPY"
  cmp -s "$bundle" "$COPY" || stop "the copy of the bundle differs from its source"
  say ''
  say "pledge setup comes next. It asks for the ONE-TIME CODE the site gave you (on paper or by its other channel): type it here,"
  say "it is not shown and not kept by this script. Then a window named pledge opens and the key holder asks for a touch or this account's password."
  say ''
  KEYS_MADE=1
  "$PLEDGE" setup "$COPY" > "$WORK/setup.out"
  rc=$?
  cat "$WORK/setup.out" >> "$LOG"
  cat "$WORK/setup.out"
  [ "$rc" = 0 ] || stop "pledge setup ended with status $rc (its words on stderr are on your screen above, not in the log)"
  first=$(sed -n 1p "$WORK/setup.out")
  second=$(sed -n 2p "$WORK/setup.out")
  case "$first" in
    "pledge is set up for "*" at the site "*.) ;;
    *) stop "pledge setup's first line is '$first', expected 'pledge is set up for <person> at the site <site>.'" ;;
  esac
  case "$second" in
    "Send this file to the administrator: /"*.enrolment) ;;
    *) stop "pledge setup's second line is '$second', expected 'Send this file to the administrator: <path>.enrolment'" ;;
  esac
  enrolment=${second#Send this file to the administrator: }
  [ -f "$enrolment" ] && [ ! -L "$enrolment" ] || stop "the enrolment file $enrolment is not there"
  person=${first#pledge is set up for }
  site=${person#* at the site }
  person=${person%% at the site *}
  site=${site%.}
  "$PLEDGE" keys list > "$WORK/keys.out" 2>&1 || stop "pledge keys list failed: $(head -1 "$WORK/keys.out")"
  : > "$WORK/fp"
  for purpose in confirmed automatic delegation connection bound; do
    fp=$(awk -v p="$purpose" '$1 == p { fp = $2; next } /^        / && fp != "" { if ($0 !~ /not-own/) { print fp; exit } fp = "" }' "$WORK/keys.out")
    if [ -z "$fp" ]; then
      [ "$purpose" = bound ] || stop "pledge keys list has no usable key of its own for '$purpose'"
      say "setup: no key 'bound' (the bundle states no backup)"
    else
      printf '%s %s\n' "$purpose" "$fp" >> "$WORK/fp"
    fi
  done
  say "setup: set up for $person at the site $site"
  # The hand-back directory and its content.
  mkdir "$HB" || stop "cannot make $HB"
  HB_MADE=1
  chmod 755 "$HB" || stop "cannot set the mode of $HB"
  [ "$(owner_of "$HB")" = "$ME" ] && [ "$(mode_of "$HB")" = 755 ] || stop "$HB is not owner $ME mode 755 after it was made"
  en=$(basename "$enrolment")
  cp "$enrolment" "$HB/$en" && chmod 644 "$HB/$en" || stop "cannot copy the enrolment file into $HB"
  cmp -s "$enrolment" "$HB/$en" || stop "the copy of the enrolment file differs from its source"
  say ''
  say_screen '=============================================================================================='
  say_screen " THE FINGERPRINTS OF THE KEYS PLEDGE MADE IN ACCOUNT $ME:"
  say_screen ''
  while read -r purpose fp; do say_screen "   $(printf '%-11s' "$purpose") $fp"; done < "$WORK/fp"
  say_screen ''
  say_screen " Compare them from THIS screen, or from paper you write at it, with what the site's enrolment"
  say_screen " prints at account $A. Never from a log file or from the hand-back directory: another account could write those."
  say_screen " To see them again later: $PLEDGE keys list"
  say_screen '=============================================================================================='
  say "fingerprints: shown on the screen only, not in this log (they are the person's to compare from the screen)"
  say "hand-back: $en sha256 $(sha_of "$HB/$en")"
  rm -f -- "${COPY:?}"
  COPY=''
  CLEANUP=''
  KEYS_MADE=0
  HB_MADE=0
  cp "$LOG" "$HB/setup.log" && chmod 644 "$HB/setup.log"
  say "Write the fingerprints down, or leave this window open. Switch to account $A and run the site's enrolment."
  say "The enrolment file is $HB/$en"
  finish 0 "setup: set up for $person at the site $site; the enrolment file is in $HB"
}

# --- confirm ---
cmd_confirm() {
  need_terminal
  in_front || stop "account $ME is not the one in front of the screen"
  HB=$SHARED/pledge-hand-back-$ME
  [ -d "$HB" ] && [ ! -L "$HB" ] && [ "$(owner_of "$HB")" = "$ME" ] || stop "$HB is not there or not yours: run setup first"
  ls -1 "$HB"/*.enrolment > "$WORK/en" 2> /dev/null
  [ "$(wc -l < "$WORK/en" | tr -d ' ')" = 1 ] || stop "$HB holds no single enrolment file: run setup first"
  en=$(basename "$(cat "$WORK/en")")
  base=${en%.enrolment}
  ho=$SHARED/pledge-hand-over-$ME
  [ -f "$ho/a-script" ] || stop "$ho/a-script is not there: account A has run retire-old already or never ran hand-over"
  ascript=$(cat "$ho/a-script")
  say "confirm: waiting up to $CONFIRM_SECONDS seconds for pledge to be connected to the broker with certificates; the site's converge must have run"
  end=$(($(date +%s) + CONFIRM_SECONDS))
  good=0
  while :; do
    if "$PLEDGE" status > "$WORK/status.out" 2>&1; then
      person=$(sed -n 's/^person: //p' "$WORK/status.out" | head -1)
      site=$(sed -n 's/^site: //p' "$WORK/status.out" | head -1)
      conn=$(sed -n 's/^broker: //p' "$WORK/status.out" | head -1)
      case "$conn" in *"not connected"*) ;; *"no standing yet"*) ;; *", connected since "*)
        if [ "$base" = "$person-$site" ] \
          && grep -Eq '^  confirmed .*  certified' "$WORK/status.out" && grep -Eq '^  automatic .*  certified' "$WORK/status.out"; then
          good=1
        fi ;;
      esac
    fi
    [ "$good" = 1 ] && break
    [ "$(date +%s)" -lt "$end" ] || break
    sleep 5
  done
  if [ "$good" != 1 ]; then
    say "last pledge status:"
    while IFS= read -r l; do say "  $l"; done < "$WORK/status.out"
    stop "after $CONFIRM_SECONDS seconds pledge is not connected to the broker of the site with certificates for confirmed and automatic (has the site's converge run? pledge asks again every 60 seconds at most)"
  fi
  printf 'confirmed %s\n' "$(now_utc)" > "$HB/confirm" || stop "cannot write $HB/confirm"
  chmod 644 "$HB/confirm"
  say ''
  say "Switch to account A. End the old pledge serve (Control-C in the window it runs in), then type, in account A's Terminal:"
  say "sh $ascript retire-old --other $ME"
  finish 0 "confirm: connected to the broker of $site as $person"
}

# --- retire-old ---
RSTATE=''
MOVED_TO=''
WAS_LOADED=0
undo_retire() {
  launchctl bootout "gui/$UID_N/$LABEL" > /dev/null 2>&1
  if [ -n "$MOVED_TO" ] && [ -d "$MOVED_TO" ]; then
    if [ -d "$STATE" ]; then mv "$STATE" "$STATE.empty-$(now_utc)" 2> /dev/null; fi
    mv "$MOVED_TO" "$STATE" 2> /dev/null
    MOVED_TO=''
  fi
  if [ "$WAS_LOADED" = 1 ]; then launchctl bootstrap "gui/$UID_N" "$PLIST" > /dev/null 2>&1; fi
}
cmd_retire_old() {
  B=$OTHER
  in_front || stop "account $ME is not the one in front of the screen: switch to it"
  RSTATE=$LOGDIR/retired-state
  if [ "$UNDO" = 1 ]; then
    [ -f "$RSTATE" ] || stop "$RSTATE is not there: no retire-old of this account to undo"
    moved=$(cat "$RSTATE")
    [ -d "$moved" ] || stop "the moved state $moved is not there"
    serves | awk -v u="$UID_N" '$3 == u { print }' > "$WORK/mine"
    ! [ -s "$WORK/mine" ] || stop "a pledge serve of account $ME runs ($(serve_text "$(head -1 "$WORK/mine")")): the package's is loaded; hold it out first (hold-launchd) and end the serve"
    if loaded; then
      out=$(launchctl bootout "gui/$UID_N/$LABEL" 2>&1)
      [ -z "$out" ] || stop "launchctl bootout printed: $out (expected no output)"
    fi
    serves | awk -v u="$UID_N" '$3 == u { print }' | head -1 > "$WORK/mine"
    [ ! -s "$WORK/mine" ] || stop "a pledge serve of account $ME still runs after the bootout"
    if [ -d "$STATE" ]; then
      state_is_empty || stop "the state of account $ME is not empty now (members: $(state_members)): a setup was made since; nothing is moved back"
      mv "$STATE" "$STATE.empty-$(now_utc)" || stop "cannot move the empty state aside"
    fi
    mv "$moved" "$STATE" || stop "cannot move $moved back to $STATE"
    rm -f -- "${RSTATE:?}"
    finish 0 "retire-old --undo: the old state is back in $STATE; no pledge serve of account $ME runs and the package's is out of launchd (start the serve you used before as you did; hold-launchd --undo loads the package's)"
  fi
  account_exists "$B" || stop "account $B does not exist"
  HB=$SHARED/pledge-hand-back-$B
  [ -d "$HB" ] && [ ! -L "$HB" ] || stop "$HB is not there: account $B has not run setup"
  [ "$(owner_of "$HB")" = "$B" ] && no_group_other_write "$HB" || stop "$HB is not owned by $B or is writable by group or other"
  [ -f "$HB/confirm" ] && [ ! -L "$HB/confirm" ] && [ "$(owner_of "$HB/confirm")" = "$B" ] || stop "$HB/confirm is not there (or not owned by $B): account $B runs confirm after the site's converge"
  serves | awk -v u="$UID_N" '$3 == u { print }' > "$WORK/mine"
  if [ -s "$WORK/mine" ]; then
    while IFS= read -r l; do say "a serve of account $ME: $(serve_text "$l")"; done < "$WORK/mine"
    stop "a pledge serve of account $ME still runs: end it (Control-C in the window it runs in), then type this line again"
  fi
  [ -d "$STATE" ] || stop "$STATE is not there: nothing to retire"
  site=$(config_site)
  if loaded; then WAS_LOADED=1; fi
  stamp=$(date -u +%Y%m%d)
  MOVED_TO=$STATE.retired-$stamp
  [ ! -e "$MOVED_TO" ] || MOVED_TO=$STATE.retired-$(now_utc)
  CLEANUP=undo_retire
  if [ "$WAS_LOADED" = 1 ]; then
    out=$(launchctl bootout "gui/$UID_N/$LABEL" 2>&1)
    [ -z "$out" ] || stop "launchctl bootout printed: $out (expected no output)"
  fi
  serves | awk -v u="$UID_N" '$3 == u { print }' > "$WORK/mine"
  [ ! -s "$WORK/mine" ] || stop "a pledge serve of account $ME runs after the bootout"
  mv "$STATE" "$MOVED_TO" || { MOVED_TO=''; stop "cannot move $STATE away"; }
  printf '%s\n' "$MOVED_TO" > "$RSTATE" || stop "cannot write $RSTATE"
  out=$(launchctl bootstrap "gui/$UID_N" "$PLIST" 2>&1)
  [ -z "$out" ] || stop "launchctl bootstrap printed: $out (expected no output)"
  end=$(($(date +%s) + SERVE_SECONDS))
  empty=0
  while :; do
    if "$PLEDGE" status > "$WORK/status.out" 2>&1 && grep -q '^person: not set$' "$WORK/status.out"; then empty=1; break; fi
    [ "$(date +%s)" -lt "$end" ] || break
    sleep 2
  done
  [ "$empty" = 1 ] || stop "after $SERVE_SECONDS seconds the package's serve does not answer with 'person: not set' (pledge status: $(head -1 "$WORK/status.out"))"
  CLEANUP=''
  rm -rf -- "${SHARED:?}/pledge-hand-over-$B"
  say "retire-old: the moved directory holds the private keys of the release before as files; deleting it is your own later step and cannot be undone: $MOVED_TO"
  say "retire-old: it named site ${site:-none}; keep it until any line of those keys you put somewhere by hand is removed"
  say "retire-old: the hand-over directory is removed; $HB belongs to account $B: in account $B, in Terminal, type: rm -r $HB"
  say "retire-old: undo with: sh $SELF retire-old --other $B --undo"
  finish 0 "retire-old: the old state is at $MOVED_TO; account $ME's pledge serve runs on an empty state, ready for a setup from another site's bundle"
}

# --- pause-other ---
cmd_pause_other() {
  B=$OTHER
  in_front || stop "account $ME is not the one in front of the screen: switch to it"
  account_exists "$B" || stop "account $B does not exist"
  if has_session "$B"; then
    stop "account $B has a session: switch to account $B (the name in the menu bar), Apple menu, Log Out, come back to account $ME and type this line again"
  fi
  serves > "$WORK/serves"
  if [ -s "$WORK/serves" ]; then
    while IFS= read -r l; do say "account $(serve_user "$l"): $(serve_text "$l")"; done < "$WORK/serves"
    stop "a pledge serve still runs on this Mac (above): end it where it runs; for account $B's, log account $B out"
  fi
  say "pause-other: there is no resume: account $B's next login is it (its serve starts then)"
  finish 0 "pause-other: account $B has no session; no pledge serve runs on this Mac"
}

case "$SUB" in
  check) cmd_check ;;
  hold-launchd) cmd_hold_launchd ;;
  hand-over) cmd_hand_over ;;
  setup) cmd_setup ;;
  confirm) cmd_confirm ;;
  retire-old) cmd_retire_old ;;
  pause-other) cmd_pause_other ;;
esac
