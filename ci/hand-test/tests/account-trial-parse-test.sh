#!/bin/sh
# Properties of ci/runner/account-trial.sh and the two files it reads and runs its parts from, on any system with sh and awk,
# against sample text and stand-ins (no Mac, no account, no launchd):
#   sh ci/hand-test/tests/account-trial-parse-test.sh
# a_system_agent_of_the_accounts_launchd_domain_is_told_from_every_other_process: of the processes of the account, those with
#   parent 1, a name on the list and, where ps gives an absolute path, a path under /usr/sbin/, /usr/libexec/ or /System/ are
#   agents; a name on the list with another parent or another path is a lookalike, a name off the list is other, and the
#   pids to end are the lookalikes and the others, never an agent.
# the_audit_session_and_the_responsible_pid_are_read_from_the_lines_procinfo_prints: the session id, the uid and the flags of the
#   group "audit info" and the responsible pid come out of both forms of the lines (`name = value` and `name value`), and a text
#   without them gives empty fields, so that the script prints the raw lines instead.
# jobprobe (ci/runner/account-trial-job.sh), its calls answered by stand-ins:
# jobprobe_tries_the_forms_of_r1_in_order_and_stops_at_the_first_that_loads
# jobprobe_ends_on_every_path_with_its_service_booted_out_its_processes_ended_and_its_directories_removed
# jobprobe_plist_carries_the_keys_the_runners_start_will_use
# jobprobe_differs_only_for_a_responsible_pid_or_audit_session_that_is_not_the_jobs_and_for_a_leftover
# jobprobe_reads_launchctl_print_and_the_jobs_own_lines
# WHAT THIS DOES NOT TEST: macOS, launchctl, ps on a Mac, whether the sample is what every Mac prints. The sample text of
# launchctl print, codesign and the job's lines is MODELLED, not measured: the record of the Mac run replaces it. Prints PASS or
# FAIL for each thing; exit 1 if any failed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/time-limit.sh" || exit 2
signals_default "$@"
LIB=$HERE/../../runner/account-trial-read.sh
JOBLIB=$HERE/../../runner/account-trial-job.sh
[ -r "$JOBLIB" ] || { echo "STOP: $JOBLIB is not there"; exit 2; }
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

# -- jobprobe: the part's own text, read ---------------------------------------------------------------------------------------
# MODELLED, NOT MEASURED: the shapes of launchctl print and of the job's lines below are what its manual page and the design lead
# to; nothing of it has been seen on a Mac.
cat > "$T/lc" <<'LC'
user/503/procession.probe = {
	active count = 1
	path = /var/run/procession-probe.abc123/p/job.plist
	state = running
	program = /bin/sh
	runs = 1
	pid = 4242
	last exit code = (never exited)
}
LC
cat > "$T/dom" <<'DOM'
user/503 = {
	type = user
	services = {
		4242      -  procession.probe
		-      0  com.apple.something.idle
		300      0  com.apple.distnoted.xpc.agent
	}
	endpoints = {
		9      0  not.a.service
	}
}
DOM
n=jobprobe_reads_launchctl_print_and_the_jobs_own_lines
same "$n: pid" "$(lc_field "$T/lc" pid)" "4242"
same "$n: a name with blanks" "$(lc_field "$T/lc" 'last exit code')" "(never exited)"
same "$n: no such field" "$(lc_field "$T/lc" nothing)" ""
same "$n: the services with a pid, none outside the block" "$(lc_services "$T/dom" | tr '\n' ',')" "4242 procession.probe,300 com.apple.distnoted.xpc.agent,"
same "$n: under the system's directories" "$(for p in /System/Library/x /usr/libexec/lsd /var/run/x /usr/libexec/../../tmp/x; do under_system "$p" && printf y || printf n; done)" "yynn"
same "$n: control characters are removed, tab and newline stay" "$(printf 'a\033[2Jb\tc\r\n' | text_filter | od -An -c | tr -s ' ')" " a [ 2 J b \t c \n"
same "$n: a line of the job" "$(printf 'dev-tty: does not open\nsleep pid: 55\n' > "$T/kv"; kv "$T/kv" 'sleep pid')" "55"

# -- jobprobe: the plist ----------------------------------------------------------------------------------------------------
job_plist procession.probe /var/run/x/probe.sh /Users/procession-ci/jobprobe /Users/procession-ci '' > "$T/plist"
job_plist procession.probe /var/run/x/probe.sh /Users/procession-ci/jobprobe /Users/procession-ci limit > "$T/plist.limit"
n=jobprobe_plist_carries_the_keys_the_runners_start_will_use
keys_ok=yes
for k in SessionCreate ProcessType LaunchOnlyOnce RunAtLoad StandardOutPath StandardErrorPath; do grep -q "<key>$k</key>" "$T/plist" || keys_ok="no ($k)"; done
for k in UserName GroupName KeepAlive LimitLoadToSessionType; do ! grep -q "<key>$k</key>" "$T/plist" || keys_ok="no ($k is there)"; done
same "$n: the keys" "$keys_ok" yes
same "$n: label, background and the session" "$(tr -d '\t\n' < "$T/plist" | grep -c '<key>Label</key><string>procession.probe</string>.*<key>SessionCreate</key><true/><key>ProcessType</key><string>Background</string>')" 1
same "$n: the limit form adds LimitLoadToSessionType Background and nothing else" "$(diff "$T/plist" "$T/plist.limit" | grep -c '^>')" 2

# -- jobprobe: the flow, against stand-ins -------------------------------------------------------------------------------------
# The part's own functions (account-trial-job.sh) run with stand-ins for what account-trial.sh gives them and for sudo, launchctl,
# codesign, sfltool, stat and ps. Every call is written down in order. Which form of the bootstrap loads, what procinfo says, whether
# a call ends the run, and whether something is left, are set by the arguments of run_jp.
ACCT=procession-ci AH=/Users/procession-ci HOME_GUARD=: HOOK=:
. "$JOBLIB"
jp_stubs() {
  say() { echo "$*" >> "$T/rec"; }
  note() { echo "finding: $*" >> "$T/rec"; }
  ok() { echo "ok: $*" >> "$T/rec"; }
  differ() { echo "DIFFERS: $*" >> "$T/rec"; }
  quote() { :; }
  quote_acct() { :; }
  scrub() { cat; }
  why() { grep . "$1" 2> /dev/null | tail -n 1; }
  raw_report() { :; }
  agents_report() { :; }
  acct_exists() { return 0; }
  domain_uid_ok() { return 0; }
  id() { echo 503; }
  tty_open() { :; }
  sudo_start() { :; }
  sleep() { :; }
  take_look() { echo "look $1" >> "$T/calls"; }
  ask() { ANSWER=y; }
  kill_acct() { echo "kill_acct" >> "$T/calls"; }
  stop() { say "STOP: $*"; $HOOK; exit 1; }
  conclude() { say "CONCLUDE: $*"; exit 0; }
  as_acct_in() { echo "as_acct_in $1 $(echo "$2" | tail -c 60 | tr '\n' ' ')" >> "$T/calls"; [ "$1" != sudo ] || return 0; return 0; }
  acct_scan() { : > "$1"; [ -z "${LEFT:-}" ] || [ "$1" != "$WORK/jp-end.cls" ] || echo "other 777 1 /bin/sh" > "$1"; }
  ps() { printf '4242 sh\n4243 sleep\n300 distnoted\n'; }
  sudo() {
    echo "sudo $*" >> "$T/calls"
    case "$1" in
      mktemp) echo /var/run/procession-probe.abc123 ;;
      tee)
        case "$2" in
          */probe.sh) cat > "$T/probe.sh" ;;
          *) cat >> "$T/plists"; echo "plist written" >> "$T/calls.n" ;;
        esac ;;
      cat) case "$2" in */job.out) cat "$T/job.out" ;; esac ;;
      stat) echo "503 procession-ci -rw-------" ;;
      test) [ -n "${STILL:-}" ] ;;
      codesign) return 0 ;;
      sfltool) printf 'Records for UID 503: x\n  name = something else\n' ;;
      launchctl)
        case "$2" in
          bootstrap|asuser)
            echo "b" >> "$T/boots"
            _k=$(wc -l < "$T/boots" | tr -d ' ')
            if [ "$_k" -ge "${LOADS_AT:-1}" ]; then : > "$T/loaded"; return 0; fi
            echo "Bootstrap failed: 5: Input/output error" >&2; return 5 ;;
          bootout) rm -f "$T/loaded" ;;
          print)
            case "$3" in
              user/503/procession.probe) [ -e "$T/loaded" ] || { echo "Could not find service" >&2; return 113; }; cat "$T/lc" ;;
              user/503) if [ -e "$T/loaded" ]; then cat "$T/dom"; else grep -v procession.probe "$T/dom"; fi ;;
              *) printf '\tpath = /System/Library/LaunchAgents/x.plist\n\tprogram = /usr/libexec/x\n' ;;
            esac ;;
          procinfo)
            if [ "$3" = "$$" ]; then printf 'audit info = {\n\tsession id = 100015\n}\n'
            else printf 'audit info = {\n\tsession id = %s\n\tflags =\n}\nresponsible pid = %s\n' "${SESSION:-100731}" "${RESP:-4242}"
              [ "$3" != "${STOP_AT:-}" ] || stop "a stop in the middle"
            fi ;;
        esac ;;
    esac
  }
}
printf 'uid: 503\nmanagername: Background\njob pid: 4242\ndev-tty: does not open\ntcc-ls-exit: 1\nsleep pid: 4243\nforeign pid: 4244\nready\n' > "$T/job.out"
# run_jp [NAME=value ...]: one run in a subshell with the stand-ins and the variables given (LOADS_AT, STOP_AT, RESP, SESSION, LEFT,
# STILL), calls in $T/calls, the record in $T/rec.
run_jp() {
  rm -f "$T/calls" "$T/rec" "$T/boots" "$T/loaded" "$T/plists" "$T/calls.n"
  : > "$T/calls"
  ( for a in "$@"; do eval "export $a"; done; WORK=$T/w; mkdir -p "$WORK"; LOG=$T/rec; jp_stubs; JP_LOGDIR=$AH/jobprobe; HOOK=:; cmd_jobprobe ) > "$T/jp.out" 2>&1
}
verbs() { grep -oE "launchctl (bootstrap|asuser|bootout)|chmod 0[0-9]+|rm -rf [^ ]+|kill_acct" "$T/calls" | tr '\n' ',' ; }

n=jobprobe_tries_the_forms_of_r1_in_order_and_stops_at_the_first_that_loads
run_jp LOADS_AT=1
same "$n: the first form loads: one bootstrap, the plist 0600" "$(grep -c '^sudo launchctl bootstrap' "$T/calls")/$(grep -c 'chmod 0600' "$T/calls")/$(grep -c 'launchctl asuser' "$T/calls")" "1/1/0"
run_jp LOADS_AT=3
same "$n: the third loads: modes 0600, 0644, 0644, the limit key once, no asuser" \
  "$(grep -o 'chmod 06[0-9]*\|chmod 0644' "$T/calls" | grep -c '0600\|0644')/$(grep -c LimitLoadToSessionType "$T/plists")/$(grep -c 'launchctl asuser' "$T/calls")" "3/1/0"
run_jp LOADS_AT=4
same "$n: the fourth form is launchctl asuser, after three plain bootstraps" "$(grep -c '^sudo launchctl bootstrap' "$T/calls")/$(grep 'launchctl' "$T/calls" | grep -n 'asuser' | sed 's/:.*//' | head -n 1)" "3/$(grep 'launchctl' "$T/calls" | grep -n 'asuser' | sed 's/:.*//' | head -n 1)"
same "$n: each form that did not load is recorded with its exit code" "$(grep -c 'R1 form [123].*did not load: bootstrap exit 5' "$T/rec")" 3
same "$n: the form that loaded is named" "$(grep -c 'R1: the first form that loaded is 4' "$T/rec")" 1
run_jp LOADS_AT=99
same "$n: where none loads the run says so and reads nothing more" "$(grep -c '^finding: R1: no form loaded' "$T/rec")/$(grep -c 'procinfo' "$T/calls")" "1/0"

n=jobprobe_ends_on_every_path_with_its_service_booted_out_its_processes_ended_and_its_directories_removed
ended() { grep -q 'launchctl bootout user/503/procession.probe' "$T/calls" && grep -q 'kill_acct' "$T/calls" && grep -q 'rm -rf /var/run/procession-probe.abc123' "$T/calls" && echo yes || echo no; }
run_jp LOADS_AT=1
same "$n: the good end" "$(ended)" yes
run_jp LOADS_AT=99
same "$n: no form loaded" "$(ended)" yes
run_jp LOADS_AT=1 STOP_AT=4243
same "$n: a stop in the middle of the readings" "$(ended)/$(grep -c 'STOP: a stop in the middle' "$T/rec")" "yes/1"
same "$n: the account's own directory is removed as the account" "$(grep -c 'as_acct_in sudo.*rm -rf "\${HOME:?}/jobprobe"' "$T/calls")" 1
run_jp LOADS_AT=1
same "$n: the order at the good end: the service out, the domain out, the processes ended, the directory removed" \
  "$(verbs | sed 's/,/\n/g' | grep -E 'bootout|kill_acct|rm -rf /var' | tr '\n' ',' | sed 's/launchctl bootout/bootout/g')" "$(printf 'bootout,bootout,bootout,kill_acct,rm -rf /var/run/procession-probe.abc123,' )"

n=jobprobe_differs_only_for_a_responsible_pid_or_audit_session_that_is_not_the_jobs_and_for_a_leftover
run_jp LOADS_AT=1
same "$n: as expected, no DIFFERS" "$(grep -c '^DIFFERS' "$T/rec")" 0
run_jp LOADS_AT=1 RESP=1310
same "$n: a responsible pid that is not the job's" "$(grep -c '^DIFFERS: R5.*responsible pid is 1310' "$T/rec")" 3
run_jp LOADS_AT=1 SESSION=100015
same "$n: the job in this shell's audit session" "$(grep -c '^DIFFERS: R5: the audit session of the job is this shell' "$T/rec")" 1
run_jp LOADS_AT=1 LEFT=1
same "$n: a process of the account left after the end" "$(grep -c '^DIFFERS: processes of procession-ci are left' "$T/rec")" 1
run_jp LOADS_AT=1 STILL=1
same "$n: the probe's directory still there" "$(grep -c "^DIFFERS: the probe's directory" "$T/rec")" 1

[ -z "${JP_DEBUG:-}" ] || { cat "$T/jp.out"; cat "$T/rec"; }
exit $FAILED
