#!/bin/sh
# Two properties of ci/runner/account-trial-read.sh, which ci/runner/account-trial.sh reads text with, on any system with sh and
# awk, against sample text of what a Mac printed on 2026-12-22 (no Mac, no account):
#   sh ci/hand-test/tests/account-trial-parse-test.sh
# a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: of the processes of the account, those with
#   parent 1, a name on the list and, where ps gives an absolute path, a path under /usr/sbin/, /usr/libexec/ or /System/ are
#   agents; a name on the list with another parent or another path is a lookalike, a name off the list is other, and the
#   pids to end are the lookalikes and the others, never an agent.
# the_audit_session_and_the_responsible_pid_are_read_from_the_lines_procinfo_prints: the session id, the uid and the flags of the
#   group "audit info" and the responsible pid come out of both forms of the lines (`name = value` and `name value`), and a text
#   without them gives empty fields, so that the script prints the raw lines instead.
# WHAT THIS DOES NOT TEST: macOS, launchctl, ps on a Mac, whether the sample is what every Mac prints. Prints PASS or FAIL for
# each thing; exit 1 if any failed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/time-limit.sh" || exit 2
signals_default "$@"
LIB=$HERE/../../runner/account-trial-read.sh
[ -r "$LIB" ] || { echo "STOP: $LIB is not there"; exit 2; }
. "$LIB"
T=$(mktemp -d "${TMPDIR:-/tmp}/account-trial-parse.XXXXXX") || { echo "STOP: no directory under ${TMPDIR:-/tmp}"; exit 2; }
trap 'rm -rf "${T:?}"' EXIT
trap 'exit 1' HUP INT TERM
ulimit -t 60
ulimit -f 20000
FAILED=0
same() { if [ "$2" = "$3" ]; then echo "PASS: $1"; else FAILED=1; echo "FAIL: $1: got '$2', wanted '$3'"; fi; }

# -- the agents ---------------------------------------------------------------------------------------------------------------
cat > "$T/ps" <<'PS'
  301     1 /usr/libexec/distnoted
  302     1 /usr/libexec/mdbulkimport
  303     1 /usr/sbin/cfprefsd
  304     1 /usr/libexec/pkd
  305     1 /usr/libexec/lsd
  306     1 /usr/libexec/trustd
  307     1 /usr/libexec/secd
  308     1 /usr/libexec/containermanagerd
  309     1 /System/Library/PrivateFrameworks/Foo Bar.framework/Support/lsd
  310     1 containermanagerd
  320   301 /usr/libexec/trustd
  321     1 /var/tmp/job/lsd
  322     1 /usr/libexec/../../var/tmp/pkd
  323     1 /bin/sh
  324     1 /Library/Job/runner-job
  325   700 /usr/bin/perl
PS
proc_class < "$T/ps" > "$T/cls"
same "a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: the agents" \
  "$(awk '$1 == "agent" { printf "%s ", $2 }' "$T/cls")" "301 302 303 304 305 306 307 308 309 310 "
same "a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: the lookalikes" \
  "$(awk '$1 == "lookalike" { printf "%s ", $2 }' "$T/cls")" "320 321 322 "
same "a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: the pids to end" \
  "$(class_pids "$T/cls" | tr '\n' ' ')" "320 321 322 323 324 325 "
same "a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: a path with a space is whole" \
  "$(class_lines "$T/cls" agent | grep -c 'Foo Bar.framework/Support/lsd$')" "1"

# -- procinfo ---------------------------------------------------------------------------------------------------------------
# The group as the operator's Mac printed it, in the form of the person's own session (i) and of the account's (ii); then the
# same lines without an equals sign; then a text without any of them.
{
  printf '%s\n' 'active count = 5' 'path = /usr/bin/perl' 'audit info = {'
  printf '\t%s\n' 'session id = 100015' 'uid = 501' 'flags = has_graphic_access, has_tty, has_console_access, has_authenticated'
  printf '%s\n' '}' 'responsible pid = 1310' 'responsible path = /System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal'
} > "$T/i"
{
  printf '%s\n' 'active count = 5' 'audit info = {'
  printf '\t%s\n' 'session id = 100731' 'uid = 503' 'flags ='
  printf '%s\n' '}' 'session = 7' 'responsible pid = 1310'
} > "$T/ii"
{
  printf '\t%s\n' 'audit info'
  printf '\t\t%s\n' 'session id 100731' 'uid 503' 'flags'
  printf '\t%s\n' 'responsible pid 1310' 'responsible path /System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal'
} > "$T/bare"
printf '%s\n' 'active count = 5' 'state = running' > "$T/none"
n=the_audit_session_and_the_responsible_pid_are_read_from_the_lines_procinfo_prints
same "$n: the person's session" "$(audit_read "$T/i")" "100015|501|has_graphic_access, has_tty, has_console_access, has_authenticated"
same "$n: the account's session, flags empty" "$(audit_read "$T/ii")" "100731|503|"
same "$n: lines without an equals sign" "$(audit_read "$T/bare")" "100731|503|"
same "$n: no audit line gives empty fields" "$(audit_read "$T/none")" "||"
same "$n: the responsible pid" "$(resp_read "$T/i" | sed 's/|.*//')" "1310"
same "$n: the raw lines are those with audit, session, asid or responsible" "$(audit_raw "$T/i" | wc -l | tr -d ' ')" "4"

exit $FAILED
