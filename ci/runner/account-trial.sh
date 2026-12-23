#!/bin/sh
# The operator's hand script for the trial of the runner account on the Mac: does the Mac's test steps run in a macOS account
# of its own, entered by sudo and never logged in, and what do they cost? It makes the account, reads what another account
# could see, runs the steps there and measures them, takes the trial away, and makes the person's own home private. One
# subcommand per part, each runnable alone, each with its own record and one RESULT line at its end. The operator's, on a Mac,
# in Terminal of their own account (not over ssh), from the root of a checkout of procession:
#   sh ci/runner/account-trial.sh account
#   sh ci/runner/account-trial.sh probe
#   sh ci/runner/account-trial.sh jobprobe
#   sh ci/runner/account-trial.sh trial [--form sudo|asuser]
#   sh ci/runner/account-trial.sh cleanup [--remove-account]
#   sh ci/runner/account-trial.sh home [--undo]
# The order is account, probe, trial, cleanup; jobprobe comes after account at any time, home stands apart (below). A subcommand
# that needs an earlier one says which.
# Nothing is read from the environment as a value: the account's name is fixed, the commit is the checkout's agent/main
# (after gastown/sync), the repository is the one the checkout's gh names.
# While trial runs, this terminal window is used for nothing else.
#
# NO TERMINAL FOR THE ACCOUNT. Everything this script starts in the account (as_acct below) runs in a session of its own
# without a controlling terminal: a small perl, started by sudo as the account, forks, the child calls setsid and execs the
# command, the parent waits and hands on the exit status. The trial runs code the person does not want near their own
# session (the clone, rustup's installer, the build scripts of every dependency, the test binaries, for hours); a process with
# a controlling terminal can open /dev/tty whatever the device's mode, read what is typed there, write to the screen and, where
# the system allows it, push keystrokes into the terminal's input. Without one it can do none of that. Its descriptors 0, 1 and
# 2 are never a terminal (the helper refuses to start the command if one is) and all above 2 are closed. The trial checks
# it first, in the account: opening /dev/tty fails there, or the trial stops before any step runs. Every sudo the script asks
# for ends with `sudo -k`, which drops the credentials of this terminal, so that a `sudo` typed here afterwards asks again.
#
# WHAT EACH ONE DOES
#   account  makes the account where there is none (sudo sysadminctl -addUser, then hides it from the login window), and
#            checks it, one line each: not a member of admin; UniqueID 501 or above; the home /Users/procession-ci there
#            with mode drwx------; and sudo -u into it gives its uid and its home. Then the account is entered once in each
#            of the two forms (below), and four lines are recorded for each: launchctl managername; the audit session of a
#            process of the account (from sudo launchctl procinfo, read while it lives) against that of this shell; the
#            responsible path procinfo names; and whether the account's pbpaste digest equals the person's own. They are
#            readings for the runner's design, not compared, except one: form (ii) with managername Aqua or LoginWindow is a
#            DIFFERS (it does not leave the person's session). Where a number cannot be extracted from procinfo, the lines of
#            it that name audit, session, asid or responsible are printed in its place (those lines only, never "ok"); the whole
#            procinfo output of the account's process goes into the record. After form (ii) the account's launchd domain is
#            read, as findings: a look at its processes, one sudo launchctl bootout user/UID, four looks over nine seconds, one
#            sudo launchctl print user/UID, one look; they answer whether bootout empties the domain and what brings it back.
#            sysadminctl asks for the new account's password on the terminal: the person chooses
#            it and needs it never again (sudo -u takes the person's own password). This script never reads, stores, prints
#            or generates it. On an account that is there, it changes nothing and checks only.
#   probe    reads only. What other accounts read today of the person's files outside the home: a file is listed only where
#            another account can reach it along its whole path (where the account is there, each is opened as the account, read
#            only, so that every directory on the path and every ACL counts; else the modes of the directories are judged),
#            the record says how many entries were left out for that, and one question for the list; each volume's Owners line, the person's home mode and whether the account can list it, then GitHub through the
#            person's gh: the repository, the collaborators with their role, the deploy keys, the counts of Actions secrets
#            and of environments, the approval for workflows of fork pull requests (and, where the API does not answer, a
#            question with the settings page named), and a question for the installed GitHub Apps (the API cannot show them
#            with a repository token). Every question that is compared takes y or n only: the question says which answer is as
#            expected, any other answer is asked again (twice more), and a line still not answered is recorded as that and
#            counts as a difference. A value that differs is a line that says so, and the run goes on to its end; the exit
#            code says whether all were as expected.
#   jobprobe needs account. Under two minutes, one y or n question. Reads on the Mac what the runner's start as a launchd job in the
#            account's own domain (user/UID) rests on, as READINGS: one throwaway job procession.probe is bootstrapped (as root, from
#            a plist in a root-owned directory under /var/run, with SessionCreate, ProcessType Background, LaunchOnlyOnce, RunAtLoad,
#            no UserName; the plist in forms R1 tries in order: a root-owned 0600 plist, mode 0644, LimitLoadToSessionType
#            Background, last launchctl asuser UID launchctl bootstrap; the first that loads is kept and each that did not is
#            recorded with its exit code and output), it prints what it sees as the account and starts two sleeps (one an ad hoc
#            signed copy, which is no Apple program), the script reads launchctl print, procinfo, codesign (anchor apple) for each
#            process of the account, the TCC directory in this shell, in form (ii) and in the job, who owns the job's output file,
#            ends the service and the domain in cleanup's order, asks whether a notification "Background Items Added" appeared and
#            reads sfltool dumpbtm. The raw output of every launchctl, codesign, procinfo and sfltool call is in the record whole,
#            under a heading with the command; one line each says what R1, R3, R4, R5, R6, R7 and R10 read, or that it could not be
#            extracted. DIFFERS only: R5 (a responsible pid of the job or of its children is not the job's own pid, or the job's audit
#            session is this shell's), a leftover of the probe after its end, a question not answered. Ended on every path (a stop, Ctrl-C,
#            a signal) by the same end: the service booted out, the account's processes ended, /var/run's directory and the account's
#            directory jobprobe removed, sudo's credentials dropped. No secret is read or written; the plist holds none.
#   trial    needs account. In the account, in its own directory trial: an anonymous clone of GitHub's agent/main (the commit
#            of the person's agent/main, which GitHub must have: gastown/sync comes first), the Rust toolchain the checkout
#            pins (the RUST= line of ci/linux/run.sh) installed by rustup from https://sh.rustup.rs in that account, then
#            facts (xcodebuild, jq, restic, launchctl managername, crontab, the person's home), then cargo fetch --locked and
#            every step of `sh ci/sweep/sweep.sh --test-steps`, each as `--step NAME` as step 3 of ci/package/release.sh runs
#            it, unattended, one at a time, under /usr/bin/time -l and taskpolicy -b, with nothing on the input, a temporary
#            directory of its own, CARGO_BUILD_JOBS the number of efficiency cores and each ended after TEST_LIMIT seconds. One
#            line for each: name, exit code, seconds, peak resident bytes. A red step does not stop the trial. The person is
#            asked nothing after the start (sudo's password is asked at the start and kept alive); it may run for hours; the
#            Mac is kept awake; Ctrl-C ends it. The record copies the set-up record, the summary and the last 60 lines of
#            the log of each red step into this script's own record, and names where the same step stands in the person's own
#            account (the newest ~/procession-archives/before-tag/*-tests). Before any step it checks that the account's
#            processes have no terminal (a line `no terminal: ok`). The agents of the account's launchd domain (below) are listed
#            and do not stop it. It runs in form (ii) where a reading at its start (one
#            launchctl managername in that form) gives Background, else in form (i); the line FORM near its start and the
#            RESULT say which and why. --form sudo or --form asuser forces one (asuser stops where that form does not run).
#   cleanup  boots out the account's launchd domain first (sudo launchctl bootout user/UID), looks four times over nine seconds
#            (ps only, no launchctl call between), ends the account's processes that are no agents of that domain, reads the
#            domain once (sudo launchctl print user/UID) and looks once more (readings, no DIFFERS), then takes away the
#            account's trial directory, .cargo and .rustup, and checks that nothing of it is left. With --remove-account (asked once more, by name) it deletes the account and its home as well. Where
#            nothing is there it says so and ends with 0.
#   home     makes the person's own home mode 0700. It reads and prints first the modes of the home, $HOME/dev and
#            $HOME/.config, the ACL line and whether the account can list the home, says what it is about to change, asks
#            once, changes that one mode and checks it (drwx------, and the listing as the account fails). The mode it found
#            is written into its record and into ~/procession-archives/hand-checks/runner-home.state; `home --undo` puts it
#            back and refuses where there is no such record. A home that is 0700 already: checked only. Another account on
#            this Mac may still read a checkout by its path; that is not this script's to say.
#
# THE TWO FORMS OF ENTERING THE ACCOUNT. (i) `sudo -u procession-ci`: the uid changes and nothing else, so the account's
# processes keep the Mach bootstrap namespace and the audit session of the person's GUI login; launchctl managername says Aqua.
# (ii) `sudo launchctl asuser UID sudo -u procession-ci`: launchctl, as root, starts the inner sudo in the domain of that uid
# (user/UID, the account's own), which should say Background and carry another audit session. Both go through the no-terminal
# helper (as_acct above), and sudo -k still ends every run. Whether a session is the person's matters for what a step can reach
# that POSIX modes do not guard: the person's windows, pasteboard and what Terminal holds through TCC. The readings of account
# decide how the runner is started; they are a recorded fact, not a check. Form (ii) brings up the account's launchd domain,
# user/UID, and with it macOS's per-user agents that run as the account.
#
# THE AGENTS OF THE DOMAIN. A process of the account is "an agent of its launchd domain" where all hold: its parent is pid 1;
# its executable's name is on the list AGENT_NAMES of account-trial-read.sh (distnoted, mdbulkimport, cfprefsd, pkd, lsd, trustd,
# secd, containermanagerd); and, where ps gives an absolute path for it, the path lies under /usr/sbin/, /usr/libexec/ or /System/.
# Such processes are listed in the record under one heading, do not stop `trial`, are no DIFFERS in cleanup and are never ended
# in a loop: ending them only makes launchd start them again. Every other process of the account stops `trial`, is ended by
# cleanup, and is a DIFFERS if it stays. A process named like an agent that fails the parent or the path test is said to be
# "not an agent" and is treated as any other. WHY A LIST AND NOT A RULE: the account can load a job of its own into its domain
# under any label, and such a job has parent 1 as well, so no rule on parent, label or owner lets the system's programs through
# and keeps the account's own out; only named system programs from a system directory pass, and the list grows by what a Mac
# shows. The looks are `ps` (the list pgrep reads, with the parent and the path), never a launchctl call.
#
# WHAT IT CHANGES: the account procession-ci (and nothing of any other account), the one mode of the person's home (home),
# and its records. Every sudo of it is for the account's own files and processes or for creating or deleting the account,
# and at every end of it (good end, stop, Ctrl-C) the person's sudo credentials of this terminal are dropped (sudo -k).
# No password, token or key is read, generated, written or printed; the output of gh is held back from the record where it
# looks like a token. No runner is registered here.
#
# SEEN ON A MAC (macOS 27.3, 2026-12-22): form (i), sudo -u: launchctl managername says Aqua, the audit session of the account's
# process is the person's own (the flags has_graphic_access, has_tty, has_console_access, has_authenticated), and the account
# reads the person's pasteboard. Form (ii), sudo launchctl asuser: managername Background, an audit session of its own (flags
# empty), the pasteboard is not reachable; the responsible process is still the person's terminal program. Form (ii) brought up
# the domain user/UID and with it agents running as the account (distnoted, mdbulkimport, cfprefsd, pkd, lsd, trustd, secd,
# containermanagerd), which stopped `trial` at its first check; pkill ended them and launchd started distnoted again; `sudo
# launchctl bootout user/UID` exited 0, and a `sudo launchctl print user/UID` right after it still succeeded and an agent was
# there with another pid (whether the print brought the domain back is not known: the readings of account and cleanup are made
# to show it). The first version of the parser for the audit session looked for a line with "audit" and "session" together and
# missed procinfo's group "audit info" with its line "session id", so both forms printed "not shown".
#
# WHAT IT DOES NOT SHOW: the trial runs the steps as a standard account by sudo; it does not show a runner started by the
# runner's own service, a job from GitHub, or a login of the account through the window server. A step that waits for a
# person's click would hang there until its limit: that is a finding. The installed GitHub Apps and, where the API refuses,
# the fork approval are answers of the person (y or n). How the steps do in the person's own account is whatever the newest record of
# release.sh step 3 says.
#
# Records: ~/procession-archives/hand-checks/runner-<subcommand>-<UTC time>.log, whose path is the last line but one; the
# last line is RESULT. A subcommand that is ended (Ctrl-C, a signal) ends the processes of the account, takes away the
# crontab line it made and writes what was measured so far (the processes of the account get the signal from the helper
# above, not from the terminal: it ends their process group, then the script ends every process of the account). The trial directory and the toolchain stay until cleanup, so that
# the logs can be read.
# Exit code: 0 every check as expected (probe, account, home, cleanup) or the trial ran through; 1 something differed or the
# run stopped; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL
unset CDPATH GH_HOST GH_REPO GH_DEBUG DEBUG

ACCT=procession-ci
AH=/Users/$ACCT
ACCT_PATH=/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin
CRON_TAG=procession-ci-trial
# How long each of the trial's steps may take, in seconds: the limit of ci/package/release.sh (TEST_LIMIT); then the clone and
# the toolchain.
TEST_LIMIT=3600
CLONE_LIMIT=600
RUSTUP_LIMIT=1800
GH_LIMIT=30
XCODE_APP=/Applications/Xcode.app/Contents/Developer

usage() {
  cat <<'USAGE'
usage, on the Mac, in the root of a checkout of procession (read the head of this script first):
  sh ci/runner/account-trial.sh account                    make the account procession-ci; check it
  sh ci/runner/account-trial.sh probe                      read what another account could see, and GitHub's settings
  sh ci/runner/account-trial.sh jobprobe                   read what the runner's start as a launchd job rests on (after account; under 2 minutes, one question)
  sh ci/runner/account-trial.sh trial [--form sudo|asuser] run the Mac's test steps in the account, measured (hours)
  sh ci/runner/account-trial.sh cleanup [--remove-account] take the trial away; with the option, the account too
  sh ci/runner/account-trial.sh home [--undo]              your home to 0700; --undo puts the mode back
Each ends with one RESULT line; the record is in ~/procession-archives/hand-checks/. Order: account, probe, trial, cleanup; jobprobe after account at any time.
trial runs in form (ii), sudo launchctl asuser, where account shows that it leaves your session; --form forces form (i) (sudo) or (ii) (asuser).
USAGE
}

refuse() {
  echo "STOP: $*" >&2
  echo "RESULT: not started: $*"
  exit 2
}

SUB=${1:-}
REMOVE=0 UNDO=0 FORCE=''
case "$SUB" in
  account|probe|jobprobe)
    [ "$#" = 1 ] || refuse "$SUB takes no argument" ;;
  trial)
    case "$#:${2:-}:${3:-}" in
      1::) ;;
      3:--form:sudo) FORCE=sudo ;;
      3:--form:asuser) FORCE=asuser ;;
      *) refuse "trial takes only --form sudo or --form asuser" ;;
    esac ;;
  cleanup)
    case "${2:-}" in '') ;; --remove-account) REMOVE=1 ;; *) refuse "cleanup takes only --remove-account" ;; esac
    [ "$#" -le 2 ] || refuse "cleanup takes only --remove-account" ;;
  home)
    case "${2:-}" in '') ;; --undo) UNDO=1 ;; *) refuse "home takes only --undo" ;; esac
    [ "$#" -le 2 ] || refuse "home takes only --undo" ;;
  -h|--help) usage; exit 0 ;;
  '') usage; exit 2 ;;
  *) refuse "no such subcommand: $SUB (sh ci/runner/account-trial.sh --help)" ;;
esac

# -- what must hold before anything is written ---------------------------------------------------------------------------------
[ -z "${CLAUDECODE:-}" ] || refuse "this is an agent session (CLAUDECODE is set): this is the operator's, in their own terminal"
[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
case "${HOME:-}" in /*) ;; *) refuse "HOME is not set" ;; esac
[ -d "$HOME" ] || refuse "HOME is not a directory"
if [ "$SUB" = trial ]; then [ "$(uname -m)" = arm64 ] || refuse "this Mac is not arm64: the trial is for the arm64 archive"; fi
GH=$(command -v gh 2> /dev/null || true)
PATH=/usr/bin:/bin:/usr/sbin:/sbin
for tool in sudo dscl stat sed awk grep head tail tee date mktemp perl ls id find ps pgrep pkill git cat rm mkdir tr sort cmp wc basename dirname sleep kill; do
  command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
done
if [ "$SUB" = jobprobe ]; then
  for tool in launchctl codesign sfltool security stat tee; do command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"; done
fi
case "$SUB" in probe|trial) [ -n "$GH" ] || refuse "gh (the GitHub CLI) is not on the PATH"; case "$GH" in /*) ;; *) refuse "$GH is no program" ;; esac ;; esac
HERE=$(cd "$(dirname "$0")" && pwd -P) || refuse "cannot find this script"
TOP=$(cd "$HERE/../.." && pwd -P) || refuse "cannot find the checkout of this script"
[ "$(git -C "$TOP" rev-parse --show-toplevel 2> /dev/null)" = "$TOP" ] || refuse "$TOP is not the top of a git checkout"
# What is read from text (the agents of the account's launchd domain, procinfo's audit and responsible lines) lives beside this
# script, where a test runs it against sample text.
[ -r "$HERE/account-trial-read.sh" ] || refuse "$HERE/account-trial-read.sh is not there: it belongs to this script"
. "$HERE/account-trial-read.sh"
# The flow of jobprobe lives beside it, where a test runs it against stand-ins.
[ -r "$HERE/account-trial-job.sh" ] || refuse "$HERE/account-trial-job.sh is not there: it belongs to this script"

ARCHIVES=$HOME/procession-archives
RECORDS=$ARCHIVES/hand-checks
HOME_STATE=$RECORDS/runner-home.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
KIND=$SUB
[ "$UNDO" = 0 ] || KIND=home-undo
LOG=$RECORDS/runner-$KIND-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$LOG" ] || refuse "$LOG is there already: start again"
( umask 077; : > "$LOG" ) || refuse "cannot write $LOG"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/runner-trial.XXXXXX") || refuse "cannot make a temporary directory"

OKS=0 DIFFS=0 NOTES=0 HOOK=: KEEP='' CAFF='' ANSWER='' SUDO_USED=0
# The form in which the account's processes are entered (as_acct): sudo (i), or asuser (ii), where ACCT_UID is the account's.
FORM=sudo ACCT_UID=''

# -- the record -------------------------------------------------------------------------------------------------------------
# scrub: what looks like a token never reaches the screen or the record.
scrub() { sed -E 's/(gh[pousr]_|github_pat_)[A-Za-z0-9_]{16,}/[token removed]/g'; }
say() { _say=$(printf '%s\n' "$*" | scrub); printf '%s\n' "$_say" >> "$LOG"; printf '%s\n' "$_say"; }
# quote FILE: its lines, marked, on the screen and in the record. quote_q: in the record only.
quote() { sed 's/^/  | /' "$1" | scrub | tee -a "$LOG"; }
quote_q() { sed 's/^/  | /' "$1" | scrub >> "$LOG"; }
# quote_acct FILE: the same for text the account wrote (clone, rustup, a step): control characters are removed first (text_filter),
# so that code of the account cannot send escape sequences to the person's terminal.
quote_acct() { text_filter < "$1" | sed 's/^/  | /' | scrub | tee -a "$LOG"; }
# One line for each check: ok (as expected), DIFFERS (not as expected), finding (recorded, not compared).
ok() { OKS=$((OKS + 1)); say "ok: $*"; }
differ() { DIFFS=$((DIFFS + 1)); say "DIFFERS: $*"; }
note() { NOTES=$((NOTES + 1)); say "finding: $*"; }

# leave RESULT CODE: the end of every run, once.
leave() {
  trap - EXIT HUP INT TERM
  [ -z "$KEEP" ] || { kill "$KEEP" > /dev/null 2>&1; wait "$KEEP" > /dev/null 2>&1; }
  [ -z "$CAFF" ] || kill "$CAFF" > /dev/null 2>&1
  rm -rf "${WORK:?}"
  say ""
  [ "$SUDO_USED" = 0 ] || drop_sudo
  say "the record, to send back:"
  say "$LOG"
  say "RESULT: $1"
  exit "$2"
}
# stop WORDS: a run that cannot go on. HOOK first: what the subcommand must leave in order.
stop() {
  trap - EXIT HUP INT TERM
  say "STOP: $*"
  $HOOK
  leave "STOPPED: $*" 1
}
on_signal() {
  trap - EXIT HUP INT TERM
  say "interrupted"
  $HOOK
  leave "STOPPED: interrupted" 1
}
on_exit() {
  trap - EXIT HUP INT TERM
  say "ended without its last line"
  $HOOK
  leave "STOPPED: ended unexpectedly" 1
}
trap on_signal HUP INT TERM
trap on_exit EXIT

# conclude: the RESULT of a run whose checks are counted.
conclude() {
  if [ "$DIFFS" = 0 ]; then
    leave "OK: $OKS as expected, $NOTES findings recorded ($1)" 0
  fi
  leave "DIFFERS: $DIFFS of $((OKS + DIFFS)) differ, $NOTES findings recorded ($1)" 1
}

say "$SUB $(date -u +%Y-%m-%dT%H:%M:%SZ)  checkout commit $(git -C "$TOP" rev-parse HEAD 2> /dev/null)  macOS $(sw_vers -productVersion 2> /dev/null) $(uname -m)"

# -- helpers -----------------------------------------------------------------------------------------------------------------
# The perl that ends a command and all it started after SECONDS (the one of ci/package/release.sh): exit 124 then.
limit_pl() {
  cat <<'PERL'
my $limit = shift @ARGV;
my $pid = fork;
defined $pid or die "cannot fork: $!\n";
if (!$pid) { exec { $ARGV[0] } @ARGV; print STDERR "cannot run $ARGV[0]: $!\n"; exit 127 }
$SIG{ALRM} = sub {
  my %below;
  for (`ps -A -o pid= -o ppid=`) { my ($child, $parent) = split; push @{ $below{$parent} }, $child }
  my @all = ($pid);
  for (my $i = 0; $i < @all; $i++) { push @all, @{ $below{$all[$i]} || [] } }
  kill "TERM", @all;
  sleep 1;
  kill "KILL", @all;
  waitpid $pid, 0;
  (my $name = $ARGV[0]) =~ s{.*/}{};
  print STDERR "no answer within $limit s: $name was ended\n";
  exit 124;
};
alarm $limit;
waitpid $pid, 0;
exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
PERL
}
limit_pl > "$WORK/limit.pl" || stop "cannot write the time limit"
# limited SECONDS COMMAND...
limited() { perl "$WORK/limit.pl" "$@"; }

acct_exists() { id -u "$ACCT" > /dev/null 2>&1; }

# The perl that runs in the account in front of every command of it (DETACH_PL, run by as_acct as `perl -e`): the command gets a
# session of its own, so that it has no controlling terminal. setsid fails in a process group leader, hence the fork. It
# refuses where descriptor 0, 1 or 2 is a terminal (the caller redirects all three), closes every descriptor above 2, and hands
# on the exit status (128 plus the signal where the command was killed). A HUP, INT or TERM that reaches it (Ctrl-C does: it is the
# terminal's foreground group) it hands to the command's whole group at once and, five seconds later, KILL; it then still waits,
# so that the exit status is the command's. The command does not get the terminal's signals itself: it has no terminal.
DETACH_PL='
use POSIX ();
for my $h (\*STDIN, \*STDOUT, \*STDERR) { if (-t $h) { print STDERR "STOP: a standard descriptor of the account is a terminal\n"; exit 125 } }
POSIX::close($_) for 3 .. 255;
my ($pid, $sig, %no) = (0, 0, INT => 2, TERM => 15, HUP => 1);
for my $name (keys %no) { $SIG{$name} = sub { $sig ||= 128 + $no{$name}; if ($pid) { kill "TERM", -$pid; kill "TERM", $pid; alarm 5 } } }
$SIG{ALRM} = sub { kill "KILL", -$pid; kill "KILL", $pid };
$pid = fork;
defined $pid or do { print STDERR "cannot fork: $!\n"; exit 125 };
if (!$pid) {
  defined POSIX::setsid() or do { print STDERR "cannot setsid: $!\n"; POSIX::_exit(125) };
  for my $name (keys %no) { $SIG{$name} = "DEFAULT" }
  $SIG{ALRM} = "DEFAULT";
  exec { $ARGV[0] } @ARGV;
  print STDERR "cannot run $ARGV[0]: $!\n";
  POSIX::_exit(127);
}
my $got;
while (($got = waitpid($pid, 0)) == -1 && $!{EINTR}) { }
my $st = $got == $pid ? $? : 125 << 8;
exit($st & 127 ? 128 + ($st & 127) : $st >> 8);
'

# as_acct SCRIPT [NAME=value ...]: SCRIPT, in sh, as the account, from /, in a session of its own without a controlling
# terminal (DETACH_PL), with the environment sudo and env give it and nothing else. Standard input, output and error are
# all redirected by the caller, to /dev/null, files or pipes, never to the terminal. Never sudo -i: it hands the command to a
# login shell, which turns the newlines of a script into continuations and expands the dollars itself. HOME is the
# account's (-H), and AH says which it must be. Nothing else of the account is started by another form.
as_acct() {
  _script=$1
  shift
  as_acct_in "$FORM" "$_script" "$@"
}
# as_acct_in FORM SCRIPT [NAME=value ...]: the same in one of the two forms of entering the account. sudo (i): sudo -u. asuser (ii):
# sudo launchctl asuser UID sudo -u: launchctl, as root, runs the inner sudo with the Mach bootstrap and the audit session of that
# uid's own domain (user/UID), which is the account's, instead of those of the person's login; the inner sudo is root's and asks for
# nothing. In both the helper runs inside, so that no terminal and no descriptor above 2 reaches the command.
as_acct_in() {
  _form=$1
  _script=$2
  shift 2
  case "$_form" in
    asuser)
      case "$ACCT_UID" in ''|*[!0-9]*) echo "the account's uid is not known" >&2; return 125 ;; esac
      ( cd / && sudo launchctl asuser "$ACCT_UID" sudo -u "$ACCT" -H env "$@" PATH="$ACCT_PATH" AH="$AH" /usr/bin/perl -e "$DETACH_PL" -- /bin/sh -c "$_script" ) ;;
    *)
      ( cd / && sudo -u "$ACCT" -H env "$@" PATH="$ACCT_PATH" AH="$AH" /usr/bin/perl -e "$DETACH_PL" -- /bin/sh -c "$_script" ) ;;
  esac
}

# What the account's scripts begin with: its HOME is the one that dscl names, never something else.
HOME_GUARD='[ -n "${HOME:-}" ] && [ "$HOME" = "$AH" ] || { echo "HOME is not $AH" >&2; exit 3; }'

# What the trial reads in the account before it starts anything there (run as as_acct does everything): whether /dev/tty
# opens, which descriptors are open, whether one of them is a terminal, and the names (never the values) of the environment.
NOTERM_PL='
use POSIX ();
if (open(my $t, "<", "/dev/tty")) { print "terminal: /dev/tty opens\n"; exit 0 }
print "terminal: none\nreason: $!\n";
my @open = grep { my $d = POSIX::dup($_); defined $d and POSIX::close($d); defined $d } 0 .. 255;
print "descriptors: @open\n";
my @tty = grep { open(my $h, "<&", $_) and -t $h } @open;
print "terminal descriptors: ", (@tty ? "@tty" : "none"), "\n";
print "environment: ", join(" ", sort keys %ENV), "\n";
'

# sudo_start: the person's password, once; kept alive while this script runs, so that nothing asks again later.
sudo_start() {
  SUDO_USED=1
  say "sudo asks for your password now, once; this script keeps it alive while it runs and drops it (sudo -k) at its end."
  sudo -v || stop "sudo did not give its credentials"
  # Ends by itself when this script's process is gone or sudo no longer answers without a password.
  ( while kill -0 "$$" 2> /dev/null; do sudo -n -v 2> /dev/null || exit 0; sleep 50; done ) &
  KEEP=$!
}

# drop_sudo: at every end of a run that asked for sudo (leave, which every end goes through), the keep-alive having been ended
# first: the credentials of this terminal are dropped, so that a sudo typed here afterwards asks for the password.
drop_sudo() {
  sudo -k > /dev/null 2>&1
  if sudo -n true > /dev/null 2>&1; then
    say "sudo -k ran, but sudo -n true still works without a password (a NOPASSWD rule in sudoers?): your sudo credentials are not dropped by this script"
  else
    say "sudo's credentials of this terminal are dropped (sudo -k; sudo -n true asks for the password now)"
  fi
}

# acct_scan FILE: the account's processes, classified (proc_class: agent, lookalike, other), into FILE. ps reads the same list
# pgrep does and gives the parent and the path as well. No launchctl call: a look must not disturb what it looks at.
acct_scan() { ps -ww -U "$ACCT" -o pid= -o ppid= -o comm= 2> /dev/null | proc_class > "$1"; }

# agents_report FILE WHEN: the agents of the account's launchd domain in FILE, under one heading in the record.
agents_report() {
  class_lines "$1" agent > "$WORK/agents.lines"
  [ -s "$WORK/agents.lines" ] || return 0
  say "agents of the launchd domain of $ACCT $2 (parent 1, a system program of the list in account-trial-read.sh; launchd starts them again when they end, so they are not ended, do not stop the trial and are no difference):"
  quote_acct "$WORK/agents.lines"
}

# kill_acct: every process of the account that is no agent of its launchd domain is ended (TERM, then KILL after ten seconds);
# then looks that none is left. The agents are listed and left alone: ending them only makes launchd start them again.
kill_acct() {
  acct_exists || return 0
  acct_scan "$WORK/ka.cls"
  if [ -n "$(class_pids "$WORK/ka.cls")" ]; then
    sudo kill $(class_pids "$WORK/ka.cls") > /dev/null 2>&1
    n=0
    while [ -n "$(class_pids "$WORK/ka.cls")" ] && [ "$n" -lt 10 ]; do sleep 1; acct_scan "$WORK/ka.cls"; n=$((n + 1)); done
    if [ -n "$(class_pids "$WORK/ka.cls")" ]; then sudo kill -KILL $(class_pids "$WORK/ka.cls") > /dev/null 2>&1; sleep 1; acct_scan "$WORK/ka.cls"; fi
  fi
  if [ -n "$(class_pids "$WORK/ka.cls")" ]; then
    say "still running as $ACCT:"
    class_lines "$WORK/ka.cls" rest > "$WORK/ka.lines"
    quote_acct "$WORK/ka.lines"
    agents_report "$WORK/ka.cls" "(not ended)"
    return 1
  fi
  say "no process of $ACCT is left, apart from the agents of its launchd domain"
  agents_report "$WORK/ka.cls" "(not ended)"
  return 0
}

# -- the account's launchd domain: readings ----------------------------------------------------------------------------------
# Form (ii) brings up user/UID. What ends it and what brings it back is not known (a bootout that exits 0 was followed by a
# domain that was loaded again and an agent with a new pid): so each step is one call and a look, in this order, and the lines
# are recorded readings (findings), never a DIFFERS. A look is acct_scan and nothing else: no launchctl call between a bootout
# and the looks that follow it.
domain_uid_ok() {
  case "$1" in ''|*[!0-9]*) return 1 ;; esac
  [ "$1" -ge 501 ] && [ "$1" != "$(id -u)" ]
}
# take_look WHEN: one look at the account's processes, recorded.
take_look() {
  acct_scan "$WORK/look.cls"
  note "reading: look $1: $(class_summary "$WORK/look.cls")"
}
# domain_bootout UID: `sudo launchctl bootout user/UID` (the first call, before any process is ended), then four looks over about
# nine seconds with nothing else in between.
domain_bootout() {
  if ! domain_uid_ok "$1"; then note "reading: the launchd domain of $ACCT is not read (its uid is \"$1\")"; return 0; fi
  sudo launchctl bootout "user/$1" > "$WORK/bo.out" 2>&1
  _brc=$?
  _bw=$(why "$WORK/bo.out")
  note "reading: sudo launchctl bootout user/$1 ended with $_brc (${_bw:-no output})"
  take_look "at once after the bootout"
  for t in 3 6 9; do sleep 3; take_look "$t s after the bootout"; done
}
# domain_print UID: ONE `sudo launchctl print user/UID`, recorded as loaded or not, then one look: whether the domain is back after
# the print shows in that look.
domain_print() {
  domain_uid_ok "$1" || return 0
  sudo launchctl print "user/$1" > /dev/null 2>&1
  _dprc=$?
  if [ "$_dprc" = 0 ]; then
    note "reading: sudo launchctl print user/$1 (once): the domain is loaded"
  else
    note "reading: sudo launchctl print user/$1 (once): the domain is not loaded (exit $_dprc)"
  fi
  take_look "right after that print"
}

# cron_gone: the one crontab line the trial makes is not there.
cron_gone() {
  acct_exists || return 0
  as_acct 'crontab -l 2> /dev/null | grep -qF "$TAG" && crontab -r' TAG="$CRON_TAG" < /dev/null > /dev/null 2>&1
  if as_acct 'crontab -l 2> /dev/null | grep -qF "$TAG"' TAG="$CRON_TAG" < /dev/null > /dev/null 2>&1; then
    say "the crontab line of the trial is STILL THERE: sudo -u $ACCT -H crontab -r"
    return 1
  fi
  return 0
}

# Questions go to the terminal, not to what stdin is. drop_typed takes away what was typed ahead.
tty_open() { exec 3< /dev/tty || stop "cannot read /dev/tty: run this in Terminal"; }
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }
# ask QUESTION: the answer in ANSWER and in the record.
ask() {
  drop_typed
  printf '%s ' "$1"
  ANSWER=''
  read -r ANSWER <&3 || ANSWER=''
  [ -n "$ANSWER" ] || ANSWER='(no answer)'
  printf 'question: %s\nanswered: %s\n' "$1" "$ANSWER" >> "$LOG"
}
# ask_expect WHAT QUESTION: a question whose answer is compared. y or n only (either case); anything else is asked again, twice
# more, and then the line is recorded as not answered. The QUESTION says which answer is as expected (always y here); n and a
# line not answered are differences, the second because it was not seen.
ask_expect() {
  _what=$1
  _tries=0
  ANSWER=''
  while [ "$_tries" -lt 3 ]; do
    ask "$2"
    case "$ANSWER" in
      y|Y) ANSWER=y; break ;;
      n|N) ANSWER=n; break ;;
    esac
    _tries=$((_tries + 1))
    if [ "$_tries" -lt 3 ]; then say "\"$ANSWER\" is neither y nor n: asked again"; else ANSWER='(not answered)'; fi
  done
  case "$ANSWER" in
    y) ok "$_what: answered y" ;;
    n) differ "$_what: answered n" ;;
    *) differ "$_what: not answered (neither y nor n in three tries): not as expected, because not seen" ;;
  esac
}

# reach_by_mode PATH: no account to try the open as. Every directory above PATH is searchable by others (x for others) or by
# the group staff (the group of every standard account), as its mode says; ACLs are not read.
reach_by_mode() {
  _d=$(dirname "$1")
  while [ "$_d" != / ] && [ "$_d" != . ]; do
    _m=$(stat -f '%Sp' "$_d" 2> /dev/null)
    _g=$(stat -f '%Sg' "$_d" 2> /dev/null)
    case "$_m" in
      ?????????[xts]) ;;
      ??????[xs]???) [ "$_g" = staff ] || return 1 ;;
      *) return 1 ;;
    esac
    _d=$(dirname "$_d")
  done
  return 0
}

# gh_read NAME ARGS...: gh, with a limit, into $WORK/NAME.out and NAME.err; the exit code is gh's. Run in the checkout.
gh_read() {
  _n=$1
  shift
  ( cd "$TOP" && limited "$GH_LIMIT" "$GH" "$@" ) > "$WORK/$_n.out" 2> "$WORK/$_n.err" < /dev/null
}
why() { grep . "$1" 2> /dev/null | tail -n 1 | text_filter; }

# unread WHAT NAME: the reading failed; says why.
unread() { differ "$1 could not be read ($(why "$WORK/$2.err")): not as expected, because not seen"; }

# -- the two forms of entering the account ------------------------------------------------------------------------------------
# What the account's processes run in. Form (i), sudo -u from this terminal, keeps the Mach bootstrap namespace and the audit
# session of the person's login (sudo changes the uid and nothing else), so launchctl managername says Aqua there. Form (ii),
# sudo launchctl asuser UID sudo -u, runs the same command in the account's own domain (user/UID): launchctl managername should
# say Background there. read_form reads each form, for the runner's design; the only line it compares is that form (ii) must not
# leave the person's session (managername Aqua or LoginWindow is a DIFFERS). Every other line is a reading: where launchctl prints
# something this script does not expect, the line says "not shown" and the whole output of the account's process is in the
# record; a form that cannot be entered is a finding and the run goes on. Nothing the person's pasteboard holds is printed or
# recorded, and not its digest either: only whether the account's digest equals the person's own.

# What the account runs in a form: the user id, the word of launchctl managername, its own pid (the person's side reads
# `launchctl procinfo` of it, as root, while it lives), the SHA-256 of what pbpaste gives there (never its contents), then it waits.
READ_SH='
echo "uid: $(id -u)"
echo "managername: $(launchctl managername 2>&1 | head -n 1)"
echo "pid: $$"
pb=$(perl -e "alarm 10; exec @ARGV" -- pbpaste 2> /dev/null | /usr/bin/shasum -a 256 2> /dev/null | awk "{ print \$1 }")
echo "pbhash: ${pb:-none}"
echo ready
sleep 15
'
EMPTY_SHA=e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855

# audit_note WHAT ACCT_PROCINFO SHELL_PROCINFO EXIT: the audit session of the account's process against this shell's, and the
# responsible process, as findings. A number that cannot be extracted gives the raw lines of procinfo with audit, session, asid or
# responsible (those lines only, never the whole output of this shell's) instead of "not shown".
audit_note() {
  _ac=$(audit_read "$2")
  _me=$(audit_read "$3")
  _asid=${_ac%%|*} _r=${_ac#*|}
  _auid=${_r%%|*} _afl=${_r#*|}
  _msid=${_me%%|*} _r=${_me#*|}
  _muid=${_r%%|*} _mfl=${_r#*|}
  if [ -n "$_asid" ] && [ -n "$_msid" ]; then
    if [ "$_asid" = "$_msid" ]; then _cmp="the same session as this shell"; else _cmp="a different session from this shell"; fi
    note "$1: audit session of the account's process: id $_asid, uid ${_auid:-not shown}, flags ${_afl:-none}; of this shell: id $_msid, uid ${_muid:-not shown}, flags ${_mfl:-none}: $_cmp (procinfo exit $4)"
  else
    note "$1: audit session: the number is not extracted (account's process: \"${_asid:-not shown}\", this shell: \"${_msid:-not shown}\"; procinfo exit $4); the lines of procinfo that name audit, session, asid or responsible follow"
    raw_report "the account's process" "$2"
    raw_report "this shell" "$3"
  fi
  _rr=$(resp_read "$2")
  _rp=${_rr%%|*} _rl=${_rr#*|}
  note "$1: responsible process of the account's process: pid ${_rp:-not shown}; ${_rl:-no line names it}"
}
# raw_report WHOSE FILE: the lines of procinfo's output in FILE with audit, session, asid or responsible, in the record.
raw_report() {
  audit_raw "$2" > "$WORK/raw.lines"
  if [ -s "$WORK/raw.lines" ]; then
    say "  $1:"
    quote "$WORK/raw.lines"
  else
    say "  $1: no such line"
  fi
}

# read_form FORM LABEL: one line each for managername, the audit session (against this shell's), the responsible path and the
# pasteboard, for the account entered in FORM (sudo or asuser).
read_form() {
  _f=$1
  _lab=$2
  _o=$WORK/rf-$_f.out
  _e=$WORK/rf-$_f.err
  _p=$WORK/rf-$_f.proc
  : > "$_o"
  : > "$_e"
  : > "$_p"
  say "-- form $_lab"
  _hook=$HOOK
  HOOK=kill_acct
  as_acct_in "$_f" "$READ_SH" < /dev/null > "$_o" 2> "$_e" &
  _bg=$!
  _n=0
  while [ "$_n" -lt 40 ] && ! grep -qx ready "$_o" 2> /dev/null && kill -0 "$_bg" 2> /dev/null; do sleep 1; _n=$((_n + 1)); done
  _pid=$(sed -n 's/^pid: //p' "$_o" | head -n 1)
  case "$_pid" in ''|*[!0-9]*) _pid='' ;; esac
  _prc=none
  if [ -n "$_pid" ] && grep -qx ready "$_o"; then
    sudo launchctl procinfo "$_pid" > "$_p" 2>&1
    _prc=$?
  fi
  sudo launchctl procinfo "$$" > "$_p.me" 2>&1
  wait "$_bg"
  _rc=$?
  HOOK=$_hook
  if [ -z "$_pid" ] || ! grep -qx ready "$_o"; then
    note "form $_lab could not be entered or did not finish its reading (exit $_rc; $(why "$_e")); its whole output is in the record only"
    { echo "  | form $_lab, standard output:"; sed 's/^/  | /' "$_o"; echo "  | form $_lab, standard error:"; sed 's/^/  | /' "$_e"; } | scrub >> "$LOG"
    return 0
  fi
  _mn=$(sed -n 's/^managername: //p' "$_o" | head -n 1)
  _mn=${_mn:-nothing printed}
  case "$_f:$_mn" in
    asuser:Aqua|asuser:LoginWindow) differ "form $_lab does not leave your session: launchctl managername is $_mn" ;;
    *) note "form $_lab: launchctl managername: $_mn" ;;
  esac
  audit_note "form $_lab" "$_p" "$_p.me" "$_prc"
  _hm=$(sed -n 's/^pbhash: //p' "$_o" | head -n 1)
  _hme=$(perl -e 'alarm 10; exec @ARGV' -- pbpaste 2> /dev/null | /usr/bin/shasum -a 256 2> /dev/null | awk '{ print $1 }')
  if [ -z "$_hme" ] || [ "$_hme" = "$EMPTY_SHA" ]; then
    _pb="not shown (your own pasteboard is empty or pbpaste gave nothing here: put some text in it and run again)"
  elif [ -z "$_hm" ] || [ "$_hm" = none ] || [ "$_hm" = "$EMPTY_SHA" ]; then
    _pb="different: pbpaste as the account gave nothing"
  elif [ "$_hm" = "$_hme" ]; then
    _pb="SAME: the account reads your pasteboard"
  else
    _pb="different: the account's pasteboard is not yours"
  fi
  note "form $_lab: pasteboard digest of the account against yours: $_pb"
  { echo "  | form $_lab, whole output of launchctl procinfo $_pid (the account's process, exit $_prc):"; sed 's/^/  | /' "$_p"; } | scrub >> "$LOG"
}

# -- account -----------------------------------------------------------------------------------------------------------------
cmd_account() {
  [ -t 0 ] || stop "this needs the terminal (sysadminctl asks for the new password there): run it in Terminal"
  sudo_start
  if acct_exists; then
    ok "the account $ACCT is there: nothing is changed, only checked"
  else
    command -v sysadminctl > /dev/null 2>&1 || stop "sysadminctl is not installed"
    say "making the account $ACCT (a standard account, no Apple ID, never logged in by the window server)."
    say "sysadminctl asks for the new account's password on this terminal. Choose one: it is yours to choose, it is not"
    say "needed again, because sudo -u takes your own password. This script never reads, stores, prints or generates it."
    sudo sysadminctl -addUser "$ACCT" -fullName "procession CI runner" -password - || stop "sysadminctl did not make the account (exit $?)"
    acct_exists || stop "sysadminctl ended with 0 and there is still no account $ACCT"
    if sudo dscl . -create "/Users/$ACCT" IsHidden 1; then
      ok "the account $ACCT was made and is hidden from the login window"
    else
      differ "the account was made, but dscl could not hide it (IsHidden)"
    fi
  fi

  members=$(dscl . -read /Groups/admin GroupMembership 2> /dev/null | sed 's/^GroupMembership://')
  if [ -z "$members" ]; then
    differ "the members of the admin group could not be read (dscl . -read /Groups/admin GroupMembership)"
  else
    case " $members " in
      *" $ACCT "*) differ "$ACCT is a member of admin: sudo dseditgroup -o edit -d $ACCT -t user admin" ;;
      *) ok "$ACCT is not a member of admin" ;;
    esac
  fi

  uid=$(dscl . -read "/Users/$ACCT" UniqueID 2> /dev/null | awk '{ print $2 }')
  case "$uid" in
    ''|*[!0-9]*) differ "the UniqueID of $ACCT could not be read"; uid='' ;;
    *) if [ "$uid" -ge 501 ]; then ok "UniqueID of $ACCT is $uid (501 or above)"; else differ "UniqueID of $ACCT is $uid, under 501"; fi ;;
  esac

  nfs=$(dscl . -read "/Users/$ACCT" NFSHomeDirectory 2> /dev/null | awk '{ print $2 }')
  if [ "$nfs" = "$AH" ]; then ok "the home of $ACCT is $AH"; else differ "the home of $ACCT is \"$nfs\", not $AH"; fi
  if [ ! -d "$AH" ]; then
    say "$AH is not there: sudo createhomedir -c -u $ACCT"
    sudo createhomedir -c -u "$ACCT" > /dev/null 2>&1
  fi
  if [ -d "$AH" ]; then
    mode=$(stat -f '%Sp' "$AH")
    if [ "$mode" = 'drwx------' ]; then
      ok "$AH exists with mode $mode"
    else
      say "$AH has mode $mode: sudo chmod 700 $AH"
      if sudo chmod 700 "$AH" && [ "$(stat -f '%Sp' "$AH")" = 'drwx------' ]; then
        ok "$AH had mode $mode and has drwx------ now (chmod 700, said here)"
      else
        differ "$AH has mode $mode and chmod 700 did not change it"
      fi
    fi
  else
    differ "$AH does not exist (createhomedir did not make it)"
  fi

  as_acct_in sudo 'id; echo "$HOME"' > "$WORK/enter.out" 2> "$WORK/enter.err" < /dev/null
  erc=$?
  l1=$(sed -n 1p "$WORK/enter.out")
  l2=$(sed -n 2p "$WORK/enter.out")
  if [ "$erc" != 0 ]; then
    differ "sudo -u $ACCT -H (id; ...) ended with $erc ($(why "$WORK/enter.err"))"
  else
    case "$l1" in
      "uid=$uid($ACCT)"*) ok "sudo -u into $ACCT gives uid $uid" ;;
      *) differ "sudo -u into $ACCT gives \"$l1\"" ;;
    esac
    if [ "$l2" = "$AH" ]; then ok "its HOME there is $AH"; else differ "its HOME there is \"$l2\""; fi
  fi

  say ""
  say "== the two forms of entering $ACCT (readings for the runner's design; compared: form (ii) must leave your session)"
  case "$uid" in
    ''|*[!0-9]*) note "the uid of $ACCT is not known: the two forms are not read" ;;
    *)
      ACCT_UID=$uid
      read_form sudo "(i) sudo -u $ACCT"
      read_form asuser "(ii) sudo launchctl asuser $uid sudo -u $ACCT"
      say ""
      say "== the launchd domain user/$uid after form (ii) (readings: does bootout empty it, and what brings it back)"
      acct_scan "$WORK/after-ii.cls"
      note "reading: look before the bootout: $(class_summary "$WORK/after-ii.cls")"
      domain_bootout "$uid"
      domain_print "$uid" ;;
  esac
  conclude "account"
}

# -- probe -------------------------------------------------------------------------------------------------------------------
cmd_probe() {
  tty_open
  ME=$(id -un)
  HAVE_ACCT=0
  if acct_exists; then
    say "sudo is asked once, here: the account $ACCT opens your files below, and later lists your home."
    sudo_start
    HAVE_ACCT=1
  fi
  say "== 1. what another account reads today"
  # Entries of yours that others' read bit allows, found by their own mode alone (at most 500) ...
  find /Users/Shared /private/tmp -maxdepth 3 -user "$ME" -perm -o+r 2> /dev/null | grep -v "^$WORK" | head -n 500 > "$WORK/modes"
  nmodes=$(wc -l < "$WORK/modes" | tr -d ' ')
  # ... of which only those another account can reach along the whole path are listed.
  : > "$WORK/readable"
  if [ "$nmodes" != 0 ]; then
    if [ "$HAVE_ACCT" = 1 ] && as_acct "$HOME_GUARD"'; printf "%s\n" "$LIST" | while IFS= read -r f; do ( exec 0< "$f" ) 2> /dev/null && printf "%s\n" "$f"; done; echo END' LIST="$(cat "$WORK/modes")" < /dev/null > "$WORK/opens" 2> "$WORK/opens.err" && [ "$(tail -n 1 "$WORK/opens")" = END ]; then
      sed '$d' "$WORK/opens" > "$WORK/readable"
      how="each opened, read only, as $ACCT (a standard account), which counts every directory on the path and every ACL"
    else
      if [ "$HAVE_ACCT" = 1 ]; then
        note "opening the files as $ACCT did not work ($(why "$WORK/opens.err")): judged by the modes of the directories instead"
      else
        note "there is no account $ACCT yet: judged by the modes of the directories on each path (ACLs are not read)"
      fi
      while IFS= read -r f; do reach_by_mode "$f" && printf '%s\n' "$f"; done < "$WORK/modes" > "$WORK/readable"
      how="each path judged by the modes of its directories (others' x, or the group staff)"
    fi
  fi
  nreach=$(wc -l < "$WORK/readable" | tr -d ' ')
  if [ "$nmodes" != 0 ]; then
    say "$nmodes entries of yours in /Users/Shared and /private/tmp have the read bit for others$([ "$nmodes" -lt 500 ] || echo ' (the first 500 found)'); $((nmodes - nreach)) of them are left out because another account cannot reach them along the whole path; $nreach are left: $how."
  fi
  if [ "$nreach" != 0 ]; then
    head -n 50 "$WORK/readable" > "$WORK/shown"
    say "files of yours in /Users/Shared and /private/tmp that other accounts can reach and read$([ "$nreach" -le 50 ] || echo " (first 50 of $nreach)"):"
    quote "$WORK/shown"
    say "One question for the whole list: is each of them meant to be readable by every account of this Mac?"
    ask_expect "the files of yours readable by other accounts" "y if each is meant to be, n if one is not:"
  else
    ok "no file of yours in /Users/Shared or /private/tmp is readable by other accounts"
  fi

  for v in /Volumes/*; do
    [ -e "$v" ] || continue
    if diskutil info "$v" > "$WORK/disk.out" 2> /dev/null; then
      own=$(sed -n 's/^.*Owners: *//p' "$WORK/disk.out" | head -n 1)
      case "$own" in
        Enabled) ok "volume $v: Owners Enabled" ;;
        Disabled) differ "volume $v: Owners Disabled (every account can read it)" ;;
        *) note "volume $v: diskutil info shows no Owners line (\"$own\")" ;;
      esac
    else
      note "volume $v: diskutil info could not read it"
    fi
  done

  hmode=$(stat -f '%Sp' "$HOME")
  if [ "$HAVE_ACCT" = 1 ]; then
    as_acct 'ls "$PH"' PH="$HOME" > /dev/null 2>&1 < /dev/null
    lrc=$?
    if [ "$lrc" = 0 ]; then lword=succeeds; else lword="fails ($lrc)"; fi
    note "your home has mode $hmode; listing it as $ACCT $lword (before the subcommand home it succeeds, after it must fail)"
    if [ "$hmode" = 'drwx------' ] && [ "$lrc" = 0 ]; then differ "your home is drwx------ and $ACCT can list it (an ACL or a group?): ls -led \"\$HOME\""; fi
  else
    note "your home has mode $hmode; there is no account $ACCT yet, so whether it can list the home was not read (account comes first)"
  fi

  say "== 2. GitHub, through your gh, in $TOP"
  if ! gh_read user api user --jq .login; then
    unread "who gh is signed in as (gh api user)" user
    say "the settings of GitHub could not be read: no gh sign-in? The rest of this part is skipped."
    conclude "probe: GitHub not read"
  fi
  LOGIN=$(sed -n 1p "$WORK/user.out")
  gh_read repo repo view --json nameWithOwner,url --jq '.nameWithOwner + " " + .url' || {
    unread "the repository (gh repo view)" repo
    conclude "probe: no repository"
  }
  R=$(awk '{ print $1 }' "$WORK/repo.out")
  URL=$(awk '{ print $2 }' "$WORK/repo.out")
  ok "the repository is $R"

  if gh_read collab api --paginate "repos/$R/collaborators" --jq '.[] | .login + " " + .role_name'; then
    sort "$WORK/collab.out" > "$WORK/collab.sorted"
    echo "$LOGIN admin" > "$WORK/collab.want"
    if cmp -s "$WORK/collab.sorted" "$WORK/collab.want"; then
      ok "collaborators: only you, as admin"
    else
      differ "collaborators (login and role) are not only you as admin:"
      quote "$WORK/collab.sorted"
    fi
  else
    unread "the collaborators" collab
  fi

  if gh_read keys api --paginate "repos/$R/keys" --jq '.[] | .title + " read_only=" + (.read_only | tostring)'; then
    if [ ! -s "$WORK/keys.out" ]; then
      ok "deploy keys: none"
    elif grep -qv ' read_only=true$' "$WORK/keys.out"; then
      differ "a deploy key can write:"
      quote "$WORK/keys.out"
    else
      ok "deploy keys: all read_only=true ($(wc -l < "$WORK/keys.out" | tr -d ' ') of them)"
    fi
  else
    unread "the deploy keys" keys
  fi

  for what in actions/secrets environments; do
    tag=$(echo "$what" | tr '/' '-')
    if gh_read "$tag" api "repos/$R/$what" --jq .total_count; then
      c=$(sed -n 1p "$WORK/$tag.out")
      if [ "$c" = 0 ]; then ok "$what: count 0"; else differ "$what: count $c, not 0"; fi
    else
      unread "the count of $what" "$tag"
    fi
  done

  if gh_read fork api "repos/$R/actions/permissions/fork-pr-contributor-approval" --jq .approval_policy; then
    p=$(sed -n 1p "$WORK/fork.out")
    if [ "$p" = all_external_contributors ]; then
      ok "fork pull request workflows: approval_policy all_external_contributors"
    else
      differ "fork pull request workflows: approval_policy is $p, not all_external_contributors"
    fi
  else
    say "the API did not answer for the approval of fork pull request workflows ($(why "$WORK/fork.err"))."
    say "Open $URL/settings/actions and read \"Approval for running fork pull request workflows from contributors\"."
    say "Expected: \"Require approval for all external contributors\" is the one selected."
    ask_expect "the approval for workflows of fork pull requests" "y if it is, n if another is selected:"
  fi

  say "GitHub Apps installed on the repository cannot be read with a repository token."
  say "Open $URL/settings/installations (Settings, Integrations, GitHub Apps) and look at each app listed there."
  say "Expected: no app has write access to the repository's code or workflows (an app with read access only is not write access)."
  ask_expect "installed GitHub Apps with write access" "y if none has write access (or none is listed), n if one has:"

  conclude "probe"
}

# -- trial -------------------------------------------------------------------------------------------------------------------
# What the account's trial leaves in order when it ends: its processes, the crontab line, what was measured so far.
trial_end() {
  HOOK=:
  say "ending the trial: the processes of $ACCT, the crontab line, the record"
  kill_acct || true
  cron_gone || true
  trial_record
}

# trial_record: the set-up record, the summary and the tail of each red step's log, into this record. Once.
RECORDED=0
trial_record() {
  [ "$RECORDED" = 0 ] || return 0
  RECORDED=1
  acct_exists || return 0
  say ""
  say "== the set-up record of the account (trial/setup.log)"
  as_acct "$HOME_GUARD"'; cat "$HOME/trial/setup.log"' < /dev/null > "$WORK/setup.log" 2>&1 && quote_q "$WORK/setup.log" || say "(none)"
  say ""
  say "== the summary"
  if [ -s "$WORK/summary" ]; then
    while IFS= read -r l; do say "$l"; done < "$WORK/summary"
  else
    say "(no step ended)"
  fi
  if [ -s "$WORK/reds" ]; then
    while IFS= read -r s; do
      say ""
      say "== the last 60 lines of the log of $s"
      as_acct "$HOME_GUARD"'; tail -n 60 "$HOME/trial/logs/$S.out"' S="$s" < /dev/null > "$WORK/red.out" 2>&1 && quote_q "$WORK/red.out" || say "(no log)"
    done < "$WORK/reds"
  fi
}

# in_record STEP: where the person's own account stands for STEP, from the newest ~/procession-archives/before-tag/*-tests.
in_record() {
  [ -n "$NEWEST" ] || { echo "no record of release.sh step 3 found in $ARCHIVES/before-tag"; return; }
  _f=$REC_LOGS/$1.out
  if [ ! -f "$_f" ]; then echo "your own account: the record $NEWEST_NAME has no log of it"; return; fi
  if awk '$2 == "exit" && $3 ~ /^[1-9]/ { bad = 1 } END { exit !bad }' "$_f" || grep -qE "^red, reported: ($1[: ]|.*/$1\\.out)" "$NEWEST"; then
    echo "your own account: RED in $NEWEST_NAME"
  else
    echo "your own account: green in $NEWEST_NAME"
  fi
}

# gated STEP: whether the gate's list of release.sh names the step.
gated() { awk -v s="$1" 'NF >= 3 && $1 !~ /^#/ && $1 == s { found = 1 } END { exit !found }' "$TOP/ci/package/release-gate.list" 2> /dev/null; }

# The script of one step, run in the account: the environment of release.sh's in_clone, the step under time -l and
# taskpolicy -b, one line STEP at the end. NAME is the step, or cargo-fetch for cargo fetch --locked.
STEP_SH='
'"$HOME_GUARD"'
. "$HOME/.cargo/env" || exit 4
unset CARGO_BUILD_TARGET RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER SWEEP_SWIFT SSH_AUTH_SOCK SSH_AGENT_PID
T=$HOME/trial
cd "$T/src" || exit 5
GIT_CONFIG_COUNT=2 GIT_CONFIG_KEY_0=commit.gpgsign GIT_CONFIG_VALUE_0=false GIT_CONFIG_KEY_1=tag.gpgsign GIT_CONFIG_VALUE_1=false
export GIT_CONFIG_COUNT GIT_CONFIG_KEY_0 GIT_CONFIG_VALUE_0 GIT_CONFIG_KEY_1 GIT_CONFIG_VALUE_1
CARGO_TARGET_DIR=$T/target
CARGO_BUILD_JOBS=$E
export CARGO_TARGET_DIR CARGO_BUILD_JOBS
if [ -z "${DEVELOPER_DIR:-}" ] && [ -d "$XA" ]; then DEVELOPER_DIR=$XA; export DEVELOPER_DIR; fi
tmp=$(mktemp -d /tmp/rt.XXXXXX) || exit 6
TMPDIR=$tmp
export TMPDIR
began=$(date +%s)
if [ "$S" = cargo-fetch ]; then
  /usr/bin/time -l taskpolicy -b perl "$T/limit.pl" "$LIM" cargo fetch --locked < /dev/null > "$T/logs/$S.out" 2>&1
else
  /usr/bin/time -l taskpolicy -b perl "$T/limit.pl" "$LIM" sh ci/sweep/sweep.sh --step "$S" < /dev/null > "$T/logs/$S.out" 2>&1
fi
rc=$?
secs=$(( $(date +%s) - began ))
peak=$(sed -n "s/^ *\([0-9][0-9]*\)  *maximum resident set size.*/\1/p" "$T/logs/$S.out" | tail -n 1)
skipped=$(grep -c SKIPPED "$T/logs/$S.out")
for f in "$tmp"/sweep/*.log; do [ -f "$f" ] && mv "$f" "$T/logs/"; done
case "$tmp" in /tmp/rt.??????) rm -rf "${tmp:?}" ;; esac
echo "STEP $S rc=$rc secs=$secs peak=${peak:-unknown} skipped=$skipped"
'

cmd_trial() {
  acct_exists || stop "there is no account $ACCT: sh ci/runner/account-trial.sh account comes first"
  : > "$WORK/summary"
  : > "$WORK/reds"
  C=$(git -C "$TOP" rev-parse --verify --quiet 'agent/main^{commit}' 2> /dev/null) || stop "this checkout has no agent/main: gastown/sync comes first"
  gh_read repo repo view --json nameWithOwner,url --jq '.nameWithOwner + " " + .url' || stop "gh could not name the repository ($(why "$WORK/repo.err"))"
  R=$(awk '{ print $1 }' "$WORK/repo.out")
  URL=$(awk '{ print $2 }' "$WORK/repo.out")
  gh_read commit api "repos/$R/commits/$C" --jq .sha || stop "GitHub does not have the commit $C of your agent/main: sh gastown/sync comes first"
  [ "$(sed -n 1p "$WORK/commit.out")" = "$C" ] || stop "GitHub names another commit than $C for it"
  E=$(sysctl -n hw.perflevel1.physicalcpu 2> /dev/null)
  case "$E" in ''|*[!0-9]*|0) E=2 ;; esac
  PH=$HOME
  NEWEST=$(ls -t "$ARCHIVES"/before-tag/*-tests 2> /dev/null | head -n 1)
  NEWEST_NAME='' REC_LOGS=''
  if [ -n "$NEWEST" ] && [ -f "$NEWEST" ]; then
    NEWEST_NAME=$(basename "$NEWEST")
    REC_LOGS=$(sed -n 's/^logs: //p' "$NEWEST" | head -n 1)
  else
    NEWEST=''
  fi

  say ""
  say "THE TRIAL of the Mac's test steps in the account $ACCT"
  say "  commit      $C (your agent/main, which GitHub has), cloned anonymously from $URL"
  say "  toolchain   rustup's installer from https://sh.rustup.rs is run in that account (download not measured: some hundred MB)"
  say "  form        the account is entered in form (ii), sudo launchctl asuser UID sudo -u, where a reading at the start shows that it"
  say "              leaves your session (managername Background); else in form (i), sudo -u, as before. It is said below, after sudo's"
  say "              password, and in RESULT.${FORCE:+ Forced by --form $FORCE.}"
  say "  steps       every step of sweep.sh --test-steps, one at a time, each ended after $TEST_LIMIT s, CARGO_BUILD_JOBS=$E"
  say "  you         are asked sudo's password now, and nothing after it. It may run for hours: the Mac is kept awake."
  say "  terminal    use this terminal window for nothing else while the trial runs. The processes of $ACCT have no terminal"
  say "              (the trial checks it first); your sudo password is kept alive for the trial and dropped (sudo -k) at its end."
  say "  Ctrl-C      ends it: the processes of $ACCT end, the crontab line goes, what was measured is written."
  say "  it stays    the directory trial and the toolchain of the account stay until: sh ci/runner/account-trial.sh cleanup"
  say ""
  sudo_start
  HOOK=trial_end
  if command -v caffeinate > /dev/null 2>&1; then
    caffeinate -i -w "$$" > /dev/null 2>&1 &
    CAFF=$!
  fi
  acct_scan "$WORK/start.cls"
  agents_report "$WORK/start.cls" "before the trial starts"
  if [ -n "$(class_pids "$WORK/start.cls")" ]; then
    say "processes of $ACCT are running before the trial starts (the agents of its launchd domain are not among them):"
    class_lines "$WORK/start.cls" rest > "$WORK/start.lines"
    quote_acct "$WORK/start.lines"
    stop "$ACCT has running processes: sh ci/runner/account-trial.sh cleanup first"
  fi

  ACCT_UID=$(id -u "$ACCT" 2> /dev/null)
  FORM=sudo
  FORM_TEXT="(i) sudo -u $ACCT"
  FORM_WHY="as before"
  case "$FORCE" in
    sudo) FORM_WHY="forced by --form sudo" ;;
    *)
      case "$ACCT_UID" in
        ''|*[!0-9]*) [ "$FORCE" != asuser ] || stop "--form asuser: the uid of $ACCT is not known"
                     FORM_WHY="the uid of $ACCT is not known, so form (ii) was not tried" ;;
        *)
          as_acct_in asuser 'launchctl managername' < /dev/null > "$WORK/form.out" 2> "$WORK/form.err"
          frc=$?
          fmn=$(head -n 1 "$WORK/form.out")
          if [ "$FORCE" = asuser ]; then
            [ "$frc" = 0 ] || stop "--form asuser: form (ii) does not work on this Mac (exit $frc; $(why "$WORK/form.err"))"
            FORM=asuser
            FORM_WHY="forced by --form asuser; managername there: ${fmn:-nothing printed}"
          elif [ "$frc" = 0 ] && [ "$fmn" = Background ]; then
            FORM=asuser
            FORM_WHY="a reading at the start gives managername Background"
          else
            FORM_WHY="form (ii) was tried and does not give Background (exit $frc; managername: ${fmn:-nothing printed}; $(why "$WORK/form.err"))"
          fi ;;
      esac ;;
  esac
  if [ "$FORM" = asuser ]; then FORM_TEXT="(ii) sudo launchctl asuser $ACCT_UID sudo -u $ACCT"; fi
  say "FORM: the account is entered in form $FORM_TEXT ($FORM_WHY)"

  say "== 4.1 the set-up"
  as_acct 'perl -e "$PL"' PL="$NOTERM_PL" < /dev/null > "$WORK/noterm.out" 2>&1
  if [ "$(sed -n 's/^terminal: //p' "$WORK/noterm.out" | head -n 1)" != none ]; then
    quote_acct "$WORK/noterm.out"
    stop "the processes of $ACCT have a terminal (or the check did not run): nothing was started there"
  fi
  fds=$(sed -n 's/^descriptors: //p' "$WORK/noterm.out" | head -n 1)
  case "$fds" in
    '0 1 2'|'0 1'|'0 2'|'1 2'|0|1|2) ;;
    *) quote_acct "$WORK/noterm.out"; stop "the account's processes hold descriptors above 2 ($fds): nothing was started there" ;;
  esac
  if [ "$(sed -n 's/^terminal descriptors: //p' "$WORK/noterm.out" | head -n 1)" != none ]; then
    quote_acct "$WORK/noterm.out"
    stop "a standard descriptor of the account's processes is a terminal: nothing was started there"
  fi
  ok "no terminal: ok, opening /dev/tty in $ACCT fails ($(sed -n 's/^reason: //p' "$WORK/noterm.out" | head -n 1 | text_filter)); open descriptors: $fds, none a terminal"
  note "the environment names the account's processes get: $(sed -n 's/^environment: //p' "$WORK/noterm.out" | head -n 1 | text_filter)"
  as_acct "$HOME_GUARD"'; rm -rf "${HOME:?}/trial" && mkdir "$HOME/trial" "$HOME/trial/logs" && chmod 700 "$HOME/trial"' < /dev/null > "$WORK/mk.out" 2>&1 \
    || { quote_acct "$WORK/mk.out"; stop "the directory trial of $ACCT could not be made"; }
  as_acct "$HOME_GUARD"'; cat > "$HOME/trial/limit.pl"' < "$WORK/limit.pl" > "$WORK/mk.out" 2>&1 \
    || { quote_acct "$WORK/mk.out"; stop "the time limit could not be written into the account"; }

  as_acct "$HOME_GUARD"'
cd "$HOME/trial" || exit 1
GIT_TERMINAL_PROMPT=0
export GIT_TERMINAL_PROMPT
{ perl limit.pl "$CL" git clone -q "$URL" src && perl limit.pl 120 git -C src -c advice.detachedHead=false checkout -q --detach "$C" \
    && echo "clone OK $(git -C src rev-parse HEAD)"; } 2>&1 | tee -a setup.log' URL="$URL" C="$C" CL="$CLONE_LIMIT" < /dev/null > "$WORK/clone.out" 2>&1
  quote_acct "$WORK/clone.out"
  grep -qx "clone OK $C" "$WORK/clone.out" || stop "no clone at the commit $C (is it on GitHub? sh gastown/sync comes first)"
  ok "clone OK at $C"

  RUST=$(as_acct "$HOME_GUARD"'; sed -n "s/^RUST=//p" "$HOME/trial/src/ci/linux/run.sh" | head -n 1' < /dev/null 2> /dev/null)
  case "$RUST" in [0-9]*.[0-9]*.[0-9]*) ;; *) stop "the RUST= line of ci/linux/run.sh at that commit is \"$RUST\", no version" ;; esac
  case "$RUST" in *[!0-9.]*) stop "the RUST= line of ci/linux/run.sh at that commit is \"$RUST\", no version" ;; esac
  say "the repository pins Rust $RUST; installing it with rustup in $ACCT (https://sh.rustup.rs, in that account)"
  as_acct "$HOME_GUARD"'
cd "$HOME/trial" || exit 1
{ curl --proto "=https" --tlsv1.2 -sSf --max-time 300 -o rustup-init.sh https://sh.rustup.rs \
    && perl limit.pl "$RL" sh rustup-init.sh -y --profile minimal --no-modify-path --default-toolchain "$RUST" \
    && echo "rustup ran OK"; } >> setup.log 2>&1
. "$HOME/.cargo/env" && echo "rust $(rustc --version)" | tee -a setup.log' RUST="$RUST" RL="$RUSTUP_LIMIT" < /dev/null > "$WORK/rust.out" 2>&1
  tail -n 3 "$WORK/rust.out" | text_filter | sed 's/^/  | /'
  case "$(grep '^rust rustc ' "$WORK/rust.out" | head -n 1)" in
    "rust rustc $RUST "*) ok "rust $RUST OK" ;;
    *) quote_acct "$WORK/rust.out"; stop "the toolchain $RUST is not installed in $ACCT (its set-up record is in this record)" ;;
  esac

  as_acct "$HOME_GUARD"'
. "$HOME/.cargo/env" 2> /dev/null
echo "xcodebuild: $(xcodebuild -version 2>&1 | tr "\n" " ")"
echo "jq: $(command -v jq || echo missing)"
echo "restic: $(command -v restic || echo missing)"
echo "managername: $(launchctl managername 2>&1)"
before=$(crontab -l 2>&1); brc=$?
echo "crontab-before: rc=$brc $(printf "%s\n" "$before" | head -n 1)"
if [ "$brc" = 0 ] && [ -n "$before" ]; then
  echo "crontab-install: not tried (the account has a crontab already)"
else
  printf "%s\n" "* * * * * true # $TAG" | crontab - > "$HOME/trial/cron.err" 2>&1; irc=$?
  echo "crontab-install: rc=$irc $(head -n 1 "$HOME/trial/cron.err")"
  echo "crontab-listed: $(crontab -l 2>&1 | head -n 1)"
  if crontab -l 2> /dev/null | grep -qF "$TAG"; then crontab -r 2> /dev/null; fi
  echo "crontab-after: $(crontab -l 2>&1 | head -n 1)"
fi
if ls "$PH" > /dev/null 2>&1; then echo "lists-home: yes"; else echo "lists-home: no"; fi
' TAG="$CRON_TAG" PH="$PH" < /dev/null > "$WORK/facts.out" 2>&1
  { echo "-- facts of the account"; cat "$WORK/facts.out"; } | as_acct "$HOME_GUARD"'; cat >> "$HOME/trial/setup.log"' > "$WORK/mk.out" 2>&1
  fact() { sed -n "s/^$1: //p" "$WORK/facts.out" | head -n 1 | text_filter; }
  xc=$(fact xcodebuild)
  case "$xc" in
    Xcode*) note "xcodebuild -version in $ACCT: $xc" ;;
    *) note "xcodebuild does not run in $ACCT (\"$xc\"): the steps that build for the Mac will be red" ;;
  esac
  for tool in jq restic; do
    p=$(fact "$tool")
    if [ "$p" = missing ]; then note "$tool is not found by $ACCT: its steps will not run, as in release.sh"; else note "$tool is at $p"; fi
  done
  fmn=$(fact managername)
  case "$FORM:$fmn" in
    asuser:Aqua|asuser:LoginWindow) differ "form $FORM_TEXT does not leave your session: launchctl managername is $fmn" ;;
    *) note "launchctl managername as $ACCT in form $FORM_TEXT, read in a session without a controlling terminal: $fmn" ;;
  esac
  note "crontab as $ACCT: before \"$(fact crontab-before)\"; install \"$(fact crontab-install)\"; listed \"$(fact crontab-listed)\"; after removal \"$(fact crontab-after)\""
  if cron_gone; then ok "the crontab line of the trial is not there"; else differ "the crontab line of the trial is still there"; fi
  note "$ACCT lists your home: $(fact lists-home) (before the subcommand home it does)"

  say ""
  say "== 4.2 the steps (nothing is asked from here on; Ctrl-C ends the trial)"
  as_acct "$HOME_GUARD"'; cd "$HOME/trial/src" && sh ci/sweep/sweep.sh --test-steps' < /dev/null > "$WORK/steps.out" 2> "$WORK/steps.err" \
    || stop "sh ci/sweep/sweep.sh --test-steps failed in the clone ($(why "$WORK/steps.err"))"
  if grep -qv '^[a-z0-9-][a-z0-9-]*$' "$WORK/steps.out" || [ ! -s "$WORK/steps.out" ]; then
    stop "the list of test steps is empty or has a name this script does not take"
  fi
  steps=$(cat "$WORK/steps.out")
  say "steps: $(echo $steps)"
  [ -z "$NEWEST" ] || say "the comparison is $NEWEST (commit $(basename "$NEWEST" -tests))"
  RAN=0 GREEN=0 RED=0 HUNG=0
  for s in cargo-fetch $steps; do
    as_acct "$STEP_SH" S="$s" E="$E" LIM="$TEST_LIMIT" XA="$XCODE_APP" < /dev/null > "$WORK/step.out" 2>&1
    line=$(grep '^STEP ' "$WORK/step.out" | tail -n 1)
    if [ -z "$line" ]; then
      quote_acct "$WORK/step.out"
      stop "the step $s gave no result line (sudo or the account failed)"
    fi
    rc=$(echo "$line" | sed -n 's/.* rc=\([0-9]*\) .*/\1/p')
    secs=$(echo "$line" | sed -n 's/.* secs=\([0-9]*\) .*/\1/p')
    peak=$(echo "$line" | sed -n 's/.* peak=\([0-9a-z]*\) .*/\1/p')
    skipped=$(echo "$line" | sed -n 's/.* skipped=\([0-9]*\).*/\1/p')
    RAN=$((RAN + 1))
    mb=''
    case "$peak" in ''|unknown|*[!0-9]*) ;; *) mb=" ($((peak / 1048576)) MB)" ;; esac
    extra=''
    [ "${skipped:-0}" = 0 ] || extra="$extra, SKIPPED printed $skipped times"
    if gated "$s"; then extra="$extra, named by the gate's list (release-gate.list)"; fi
    if [ "$s" != cargo-fetch ]; then extra="$extra, $(in_record "$s")"; fi
    text="step $s: exit $rc, $secs s, peak $peak bytes$mb$extra"
    echo "$text" >> "$WORK/summary"
    if [ "$rc" = 0 ]; then
      GREEN=$((GREEN + 1))
      ok "$text"
    else
      RED=$((RED + 1))
      echo "$s" >> "$WORK/reds"
      if [ "$rc" = 124 ]; then
        HUNG=$((HUNG + 1))
        note "$text: NO ANSWER within $TEST_LIMIT s, ended (a finding)"
      else
        case "$extra" in
          *"green in"*) note "$text: RED here and green in your own account (the finding of point 4)" ;;
          *) note "$text: RED" ;;
        esac
      fi
    fi
  done

  say ""
  as_acct "$HOME_GUARD"'; du -sh "$HOME/.cargo" "$HOME/.rustup" "$HOME/trial"' < /dev/null > "$WORK/du.out" 2>&1
  echo "disk use of the account:" >> "$WORK/summary"
  sed 's/^/  /' "$WORK/du.out" >> "$WORK/summary"
  note "disk use of the account: $(text_filter < "$WORK/du.out" | tr '\n' ';' | sed 's/[[:space:]][[:space:]]*/ /g')"
  trial_end
  HOOK=:
  if [ "$RED" = 0 ]; then rword="all green"; else rword="$RED red ($(tr '\n' ' ' < "$WORK/reds" | sed 's/ $//'))"; fi
  dword=''
  [ "$DIFFS" = 0 ] || dword=", $DIFFS lines DIFFER"
  leave "DONE: ran $RAN steps (with cargo fetch) in $ACCT in form $FORM_TEXT ($FORM_WHY), $GREEN green, $rword, $HUNG ended at the limit$dword; the trial directory and the toolchain stay until cleanup" 0
}

# -- cleanup -----------------------------------------------------------------------------------------------------------------
cmd_cleanup() {
  if ! acct_exists; then
    ok "there is no account $ACCT: nothing is there"
    leave "OK: nothing to clean up (no account $ACCT)" 0
  fi
  [ "$REMOVE" = 0 ] || tty_open
  sudo_start
  # The order is the one the readings need: the account's launchd domain is booted out first, the looks follow with nothing
  # else in between, then the processes that are no agents of it are ended, then ONE launchctl print and one more look.
  U=$(id -u "$ACCT")
  domain_bootout "$U"
  kill_acct || differ "processes of $ACCT could not be ended"
  domain_print "$U"
  as_acct "$HOME_GUARD"'; rm -rf "${HOME:?}/trial" "${HOME:?}/.cargo" "${HOME:?}/.rustup"' < /dev/null > "$WORK/rm.out" 2>&1 || differ "the trial directory, .cargo or .rustup of $ACCT could not be removed"
  # What the trial's steps made under /tmp as the account (rt.XXXXXX), by its full path each; nothing of anyone else's.
  find /private/tmp -maxdepth 1 -user "$ACCT" -name 'rt.??????' 2> /dev/null > "$WORK/tmps"
  while IFS= read -r d; do
    case "$d" in /private/tmp/rt.??????) as_acct 'rm -rf "$D"' D="$d" < /dev/null > /dev/null 2>&1 ;; esac
  done < "$WORK/tmps"
  cron_gone || differ "the crontab line of the trial is still there"
  if as_acct '[ ! -e "$HOME/trial" ] && [ ! -e "$HOME/.cargo" ] && [ ! -e "$HOME/.rustup" ]' < /dev/null > /dev/null 2>&1; then
    ok "the trial directory, .cargo and .rustup of $ACCT are gone"
  else
    differ "something of the trial directory, .cargo or .rustup is still in $AH"
  fi
  acct_scan "$WORK/end.cls"
  if [ -n "$(class_pids "$WORK/end.cls")" ]; then
    differ "processes of $ACCT are left that are no agents of its launchd domain:"
    class_lines "$WORK/end.cls" rest > "$WORK/end.lines"
    quote_acct "$WORK/end.lines"
  else
    ok "no process of $ACCT is left that is no agent of its launchd domain"
  fi
  agents_report "$WORK/end.cls" "at the end (not a difference)"

  if [ "$REMOVE" = 1 ]; then
    say "--remove-account: this deletes the account $ACCT and its home $AH, and cannot be undone."
    ask "Type the account's name, $ACCT, to delete it; anything else leaves it:"
    if [ "$ANSWER" = "$ACCT" ]; then
      command -v sysadminctl > /dev/null 2>&1 || stop "sysadminctl is not installed"
      ! domain_uid_ok "$U" || sudo launchctl bootout "user/$U" > /dev/null 2>&1
      kill_acct || true
      sudo sysadminctl -deleteUser "$ACCT" || differ "sysadminctl -deleteUser ended with $?"
      if [ -d "$AH" ] && [ ! -L "$AH" ] && ! acct_exists; then
        say "sysadminctl left the home $AH: removing it (the account is gone)"
        sudo rm -rf "${AH:?}"
      fi
      if acct_exists; then differ "the account $ACCT is still there"; else ok "the account $ACCT is gone"; fi
      if [ -e "$AH" ]; then differ "$AH is still there"; else ok "$AH is gone"; fi
    else
      note "the account was not deleted: the answer was not its name"
    fi
  fi
  conclude "cleanup"
}

# -- home --------------------------------------------------------------------------------------------------------------------
# listing_as_acct: whether the account can list the person's home, into the record; sets LRC and LIST_WORD.
listing_as_acct() {
  if ! acct_exists; then LRC=none LIST_WORD="not read (no account $ACCT yet)"; return; fi
  as_acct 'ls "$PH"' PH="$HOME" > "$WORK/ls.out" 2> "$WORK/ls.err" < /dev/null
  LRC=$?
  if [ "$LRC" = 0 ]; then LIST_WORD="succeeds"; else LIST_WORD="fails with: $(why "$WORK/ls.err")"; fi
}

cmd_home() {
  if [ "$UNDO" = 1 ]; then
    [ -f "$HOME_STATE" ] || stop "no record of an earlier change at $HOME_STATE: there is nothing to put back"
    old=$(sed -n 's/^MODE=//p' "$HOME_STATE" | head -n 1)
    case "$old" in [0-7][0-7][0-7]) ;; *) stop "$HOME_STATE holds no mode (\"$old\")" ;; esac
    now=$(stat -f '%Lp' "$HOME")
    say "your home has mode $now; the record says it was $old before home changed it"
    chmod "$old" "$HOME" || stop "chmod $old on your home failed"
    if [ "$(stat -f '%Lp' "$HOME")" = "$old" ]; then
      ok "your home has mode $old again"
      mv "$HOME_STATE" "$HOME_STATE.done" || differ "the record $HOME_STATE could not be moved to $HOME_STATE.done"
    else
      differ "your home has mode $(stat -f '%Lp' "$HOME"), not $old"
    fi
    conclude "home --undo"
  fi

  tty_open
  say "== before"
  for p in "$HOME" "$HOME/dev" "$HOME/.config"; do
    if [ -e "$p" ]; then say "  $(stat -f '%Sp %N' "$p")"; else say "  $p is not there"; fi
  done
  say "  ACL and mode of the home:"
  ls -led "$HOME" | sed 's/^/  | /' | tee -a "$LOG"
  hmode=$(stat -f '%Sp' "$HOME")
  oldmode=$(stat -f '%Lp' "$HOME")
  acct_exists && sudo_start
  listing_as_acct
  note "listing your home as $ACCT: $LIST_WORD"

  if [ "$hmode" = 'drwx------' ]; then
    ok "your home is drwx------ already: nothing is changed, only checked"
  else
    say ""
    say "This changes one thing: the mode of your home $HOME, from $hmode ($oldmode) to drwx------ (700)."
    say "The way back is: sh ci/runner/account-trial.sh home --undo (the mode it found, $oldmode, is written into this record)."
    ask "Change it? y to go on, anything else leaves it:"
    case "$ANSWER" in
      y|Y) ;;
      *) say "nothing was changed"; leave "NOT DONE: your home was not changed (the answer was not y)" 1 ;;
    esac
    printf 'MODE=%s\nWAS=%s\nDATE=%s\n' "$oldmode" "$hmode" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "$HOME_STATE" || stop "cannot write $HOME_STATE"
    say "the mode it found: $oldmode ($hmode), written to $HOME_STATE"
    chmod 700 "$HOME" || stop "chmod 700 on your home failed"
    after=$(stat -f '%Sp' "$HOME")
    if [ "$after" = 'drwx------' ]; then ok "your home is $after now"; else differ "your home is $after, not drwx------"; fi
    listing_as_acct
    if [ "$LRC" = none ]; then
      note "listing your home as $ACCT: $LIST_WORD"
    elif [ "$LRC" != 0 ] && grep -q 'Permission denied' "$WORK/ls.err"; then
      ok "listing your home as $ACCT fails with Permission denied"
    else
      differ "listing your home as $ACCT: $LIST_WORD"
    fi
  fi
  conclude "home"
}

case "$SUB" in
  account) cmd_account ;;
  probe) cmd_probe ;;
  jobprobe) cmd_jobprobe ;;
  trial) cmd_trial ;;
  cleanup) cmd_cleanup ;;
  home) cmd_home ;;
esac
