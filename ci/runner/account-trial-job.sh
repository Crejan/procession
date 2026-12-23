# The flow of `sh ci/runner/account-trial.sh jobprobe`, sourced by that script and by ci/hand-test/tests/account-trial-parse-test.sh,
# which runs it here against stand-ins for sudo, launchctl and the rest (the order of the calls, the plist, the forms of R1, the end
# on every path). Plain sh. It uses what account-trial.sh defines (say, note, ok, differ, quote, scrub, why, acct_scan, kill_acct,
# as_acct_in, take_look, ask, domain_uid_ok, stop) and what account-trial-read.sh reads.
#
# WHAT IT IS FOR. The runner's start is to be a launchd job in the runner account's own domain, user/UID. What that rests on no
# agent has seen on a Mac. This part reads it, as READINGS, not comparisons: every call of launchctl, codesign, procinfo and
# sfltool is written into the record whole, under a heading naming the command, and nothing of it is shortened or reformatted
# (the parser of the start is cut from it later). On top, one line each for R1, R3, R4, R5, R6, R7 and R10 says what was read, or
# that it could not be extracted, with the lines looked at. Only three things are a DIFFERS: R5 (the responsible pid of the job or
# of a child of it is not the job's own pid, or the audit session of the job is this shell's), anything of the probe left after
# its end, and a question not answered.

JP_LABEL=procession.probe
# The job's own script. Written by root, mode 0755, in a directory of root's under /var/run: the account runs it and cannot change it.
JP_SH='
echo "uid: $(id -u)"
echo "managername: $(launchctl managername 2>&1 | head -n 1)"
echo "job pid: $$"
echo "keychains: $(security list-keychains -d user 2>&1 | tr "\n" " ")"
echo "identity: $(security find-identity -v 2>&1 | tail -n 1)"
/bin/ls "/Library/Application Support/com.apple.TCC/" > /dev/null 2>&1
echo "tcc-ls-exit: $?"
if ( exec 3< /dev/tty ) 2> /dev/null; then echo "dev-tty: opens"; else echo "dev-tty: does not open"; fi
/bin/sleep 60 &
echo "sleep pid: $!"
F=$HOME/jobprobe/psleep
if cp /bin/sleep "$F" 2> /dev/null && codesign -s - -f "$F" > /dev/null 2>&1; then
  "$F" 60 &
  echo "foreign pid: $!"
else
  echo "foreign pid: none (an ad hoc signed copy of sleep could not be made)"
fi
echo ready
wait
'

JP_DIR='' JP_UID='' JP_FORM='' JP_PID='' JP_SLEEP='' JP_FOREIGN=''
JP_LOGDIR=$AH/jobprobe

# raw_rec HEADING FILE [EXIT]: the file whole under a heading, in the record only (never on the terminal).
raw_rec() {
  { printf '  -- $ %s%s\n' "$1" "${3:+  (exit $3)}"; sed 's/^/  | /' "$2"; } | scrub >> "$LOG"
}
# sudo_raw COMMAND...: sudo COMMAND with its whole output (both streams) in $WORK/raw.out and, under the command's name, in the record.
sudo_raw() {
  _cmd=''
  for _a in "$@"; do
    case "$_a" in ''|*[!A-Za-z0-9._/:=@%+,-]*) _cmd="$_cmd '$_a'" ;; *) _cmd="$_cmd $_a" ;; esac
  done
  sudo "$@" < /dev/null > "$WORK/raw.out" 2>&1
  _rrc=$?
  raw_rec "sudo$_cmd" "$WORK/raw.out" "$_rrc"
  return "$_rrc"
}

# jp_rm: what the probe made outside the account's processes: its directory under /var/run, and the account's directory jobprobe.
jp_rm() {
  case "$JP_DIR" in /var/run/procession-probe.??????) sudo rm -rf "$JP_DIR" ;; esac
  JP_DIR=''
  as_acct_in sudo "$HOME_GUARD"'; rm -rf "${HOME:?}/jobprobe"' < /dev/null > /dev/null 2>&1
}
# jp_end: the end of every run, the one HOOK of it (a stop, Ctrl-C, a signal, the good end): the service booted out, the sleeps ended,
# the directories removed. Safe to run twice. sudo's credentials are dropped by leave, which every end goes through.
jp_end() {
  HOOK=:
  say "ending the probe: its service, its processes, its directories"
  [ -z "$JP_UID" ] || sudo launchctl bootout "user/$JP_UID/$JP_LABEL" > /dev/null 2>&1
  kill_acct || true
  jp_rm
}

# jp_try N TEXT MODE LIMIT VIA: one form of the bootstrap. The plist is written as root into the directory p (mode 0700) of the probe's
# directory, given MODE, bootstrapped (VIA direct: sudo launchctl bootstrap user/UID FILE; asuser: sudo launchctl asuser UID launchctl
# bootstrap user/UID FILE); it loaded where the exit is 0 and the service is in `launchctl print`. The plist is removed after it.
jp_try() {
  _n=$1 _text=$2 _mode=$3 _lim=$4 _via=$5
  _f=$JP_DIR/p/job.plist
  job_plist "$JP_LABEL" "$JP_DIR/probe.sh" "$JP_LOGDIR" "$AH" "$_lim" | sudo tee "$_f" > /dev/null || { note "R1 form $_n ($_text): the plist could not be written"; return 1; }
  sudo chmod "$_mode" "$_f" || { note "R1 form $_n ($_text): chmod $_mode failed"; return 1; }
  if [ "$_via" = asuser ]; then
    sudo_raw launchctl asuser "$JP_UID" launchctl bootstrap "user/$JP_UID" "$_f"
  else
    sudo_raw launchctl bootstrap "user/$JP_UID" "$_f"
  fi
  _brc=$?
  _bw=$(why "$WORK/raw.out")
  sudo_raw launchctl print "user/$JP_UID/$JP_LABEL" > /dev/null
  _prc=$?
  sudo rm -f "$_f"
  if [ "$_brc" = 0 ] && [ "$_prc" = 0 ]; then
    note "R1 form $_n ($_text): loaded: bootstrap exit 0, the service is in launchctl print"
    return 0
  fi
  note "R1 form $_n ($_text): did not load: bootstrap exit $_brc (${_bw:-no output}); launchctl print of the service exit $_prc"
  [ "$_brc" != 0 ] || sudo launchctl bootout "user/$JP_UID/$JP_LABEL" > /dev/null 2>&1
  return 1
}

# jp_account_text WHAT FILE: what the account wrote, as the person's terminal sees it: control characters removed, in the record too.
jp_account_text() {
  text_filter < "$2" > "$WORK/at.txt"
  raw_rec "$1" "$WORK/at.txt"
  quote "$WORK/at.txt"
}

# jp_p5: the readings for the process check: the services of user/UID, and for each process of the account its service, the
# definition's path and program, and codesign's verdict on the running code (R3, R4).
jp_p5() {
  sudo_raw launchctl print "user/$JP_UID" > /dev/null
  cp "$WORK/raw.out" "$WORK/dom.out"
  lc_services "$WORK/dom.out" > "$WORK/svc.list"
  note "R3: sudo launchctl print user/$JP_UID lists $(wc -l < "$WORK/svc.list" | tr -d ' ') services with a pid"
  ps -ww -U "$ACCT" -o pid= -o comm= 2> /dev/null > "$WORK/pids.list"
  while read -r _pid _comm; do
    case "$_pid" in ''|*[!0-9]*) continue ;; esac
    _role=''
    [ "$_pid" != "$JP_PID" ] || _role=" (the job's own sh)"
    [ "$_pid" != "$JP_SLEEP" ] || _role=" (the job's sleep)"
    [ "$_pid" != "$JP_FOREIGN" ] || _role=" (the job's ad hoc signed copy of sleep)"
    _lab=$(awk -v p="$_pid" '$1 == p { print $2; exit }' "$WORK/svc.list")
    _def="not listed as a service of user/$JP_UID"
    case "$_lab" in
      '') ;;
      *[!A-Za-z0-9._:@+-]*) _def="listed as a service with a label this script does not pass on" ;;
      *)
        sudo_raw launchctl print "user/$JP_UID/$_lab" > /dev/null
        _dp=$(lc_field "$WORK/raw.out" path)
        _dg=$(lc_field "$WORK/raw.out" program)
        _sys=no
        if under_system "$_dp" && { [ -z "$_dg" ] || under_system "$_dg"; }; then _sys=yes; fi
        _def="service $_lab, definition path ${_dp:-could not extract}, program ${_dg:-could not extract}, under the system's directories: $_sys" ;;
    esac
    sudo_raw codesign --verify -R='anchor apple' "$_pid" > /dev/null
    _cs=$?
    note "R3/R4: pid $_pid $_comm$_role: $_def; codesign anchor apple exit $_cs"
  done < "$WORK/pids.list"
}

# jp_r5 ROLE FILE: R5 for one process of the probe: its responsible pid against the job's own.
jp_r5() {
  _rr=$(resp_read "$2")
  _rp=${_rr%%|*} _rl=${_rr#*|}
  if [ -z "$_rp" ]; then
    note "R5: $1: the responsible pid could not be extracted (lines looked at: ${_rl:-none})"
  elif [ "$_rp" = "$JP_PID" ]; then
    ok "R5: $1: the responsible pid is $_rp, the job's own ($_rl)"
  else
    differ "R5: $1: the responsible pid is $_rp, the job's own is $JP_PID ($_rl)"
  fi
}

# jp_audit: the audit session of the job against this shell's (R5).
jp_audit() {
  _ac=$(audit_read "$WORK/pi.job")
  _me=$(audit_read "$WORK/pi.me")
  _as=${_ac%%|*} _r=${_ac#*|} _au=${_r%%|*} _af=${_r#*|}
  _ms=${_me%%|*}
  if [ -z "$_as" ] || [ -z "$_ms" ]; then
    note "R5: audit session: the number could not be extracted (the job: \"${_as:-not shown}\", this shell: \"${_ms:-not shown}\"); the lines that name audit, session, asid or responsible follow"
    raw_report "the job" "$WORK/pi.job"
    raw_report "this shell" "$WORK/pi.me"
  elif [ "$_as" = "$_ms" ]; then
    differ "R5: the audit session of the job is this shell's ($_as)"
  else
    ok "R5: the audit session of the job is $_as, this shell's is $_ms; uid ${_au:-not shown}, flags ${_af:-none}"
  fi
}

# jp_ask_reading WHAT QUESTION: y or n, recorded as a reading; anything else is asked again, twice more; not answered is a DIFFERS.
jp_ask_reading() {
  _t=0
  ANSWER=''
  while [ "$_t" -lt 3 ]; do
    ask "$2"
    case "$ANSWER" in y|Y) ANSWER=y; break ;; n|N) ANSWER=n; break ;; esac
    _t=$((_t + 1))
    if [ "$_t" -lt 3 ]; then say "\"$ANSWER\" is neither y nor n: asked again"; else ANSWER='(not answered)'; fi
  done
  case "$ANSWER" in
    y|n) note "$1: answered $ANSWER" ;;
    *) differ "$1: not answered (neither y nor n in three tries)" ;;
  esac
}

cmd_jobprobe() {
  acct_exists || stop "there is no account $ACCT: sh ci/runner/account-trial.sh account comes first"
  JP_UID=$(id -u "$ACCT")
  domain_uid_ok "$JP_UID" || stop "the uid of $ACCT is \"$JP_UID\": not a standard account's"
  ACCT_UID=$JP_UID
  tty_open
  say "jobprobe: what the runner's start as a launchd job in the domain user/$JP_UID of $ACCT rests on (R1, R3 to R7, R10 of the design)."
  say "It starts one throwaway job in that domain, reads it, ends it, and asks one question (y or n). Under two minutes; this window is used for nothing else."
  sudo_start
  acct_scan "$WORK/jp-start.cls"
  if [ -n "$(class_pids "$WORK/jp-start.cls")" ]; then
    class_lines "$WORK/jp-start.cls" rest > "$WORK/jp-start.lines"
    quote_acct "$WORK/jp-start.lines"
    stop "$ACCT has running processes: sh ci/runner/account-trial.sh cleanup first"
  fi
  if sudo_raw launchctl print "user/$JP_UID" > /dev/null; then
    note "reading: before the first bootstrap, user/$JP_UID is loaded"
    ! grep -qF "$JP_LABEL" "$WORK/raw.out" || stop "a service $JP_LABEL of a former probe is in user/$JP_UID: sh ci/runner/account-trial.sh cleanup first"
  else
    note "reading: before the first bootstrap, user/$JP_UID is not loaded (print exit $?)"
  fi

  # -- P1: the probe's files
  JP_DIR=$(sudo mktemp -d /var/run/procession-probe.XXXXXX) || stop "cannot make a directory under /var/run"
  HOOK=jp_end
  case "$JP_DIR" in /var/run/procession-probe.??????) ;; *) JP_DIR=''; stop "mktemp gave an odd directory" ;; esac
  sudo chmod 0755 "$JP_DIR" && sudo mkdir -m 0700 "$JP_DIR/p" || stop "cannot make the probe's directories"
  printf '%s' "$JP_SH" | sudo tee "$JP_DIR/probe.sh" > /dev/null && sudo chmod 0755 "$JP_DIR/probe.sh" || stop "cannot write the probe's script"
  as_acct_in sudo "$HOME_GUARD"'; rm -rf "${HOME:?}/jobprobe" && mkdir "$HOME/jobprobe" && chmod 700 "$HOME/jobprobe"' < /dev/null > "$WORK/mk.out" 2>&1 \
    || { quote_acct "$WORK/mk.out"; stop "the directory jobprobe of $ACCT could not be made"; }

  # -- P2: the bootstrap, in the forms of R1, in order, up to the first that loads
  say "== the bootstrap (R1): a root-owned 0600 plist; mode 0644; LimitLoadToSessionType Background; launchctl asuser"
  JP_FORM=''
  if jp_try 1 "root-owned plist, mode 0600" 0600 '' direct; then JP_FORM=1
  elif jp_try 2 "mode 0644" 0644 '' direct; then JP_FORM=2
  elif jp_try 3 "mode 0644, LimitLoadToSessionType Background" 0644 limit direct; then JP_FORM=3
  elif jp_try 4 "launchctl asuser $JP_UID launchctl bootstrap, mode 0644" 0644 '' asuser; then JP_FORM=4
  fi
  if [ -z "$JP_FORM" ]; then
    note "R1: no form loaded the job; R3 to R7 and R10 are not read"
    jp_end
    conclude "jobprobe: R1 no form loaded"
  fi
  note "R1: the first form that loaded is $JP_FORM"

  # -- P3: the job's pid and what it printed
  _poll=0
  JP_PID=''
  while [ "$_poll" -lt 10 ]; do
    sudo_raw launchctl print "user/$JP_UID/$JP_LABEL" > /dev/null
    JP_PID=$(lc_field "$WORK/raw.out" pid)
    sudo cat "$JP_LOGDIR/job.out" > "$WORK/job.raw" 2> /dev/null
    case "$JP_PID" in ''|*[!0-9]*) JP_PID='' ;; esac
    if [ -n "$JP_PID" ] && grep -qx ready "$WORK/job.raw"; then break; fi
    _poll=$((_poll + 1))
    sleep 1
  done
  text_filter < "$WORK/job.raw" > "$WORK/job.txt"
  JP_SLEEP=$(kv "$WORK/job.txt" "sleep pid")
  JP_FOREIGN=$(kv "$WORK/job.txt" "foreign pid")
  case "$JP_SLEEP" in ''|*[!0-9]*) JP_SLEEP='' ;; esac
  case "$JP_FOREIGN" in ''|*[!0-9]*) JP_FOREIGN='' ;; esac
  jp_account_text "what the job printed (job.out, filtered)" "$WORK/job.raw"
  sudo cat "$JP_LOGDIR/job.err" > "$WORK/job.errraw" 2> /dev/null
  jp_account_text "what the job wrote to its standard error (job.err, filtered)" "$WORK/job.errraw"
  if [ -z "$JP_PID" ]; then
    note "the job's pid could not be extracted from launchctl print after 10 s (lines looked at: $(grep -E '^[[:space:]]*(pid|state) = ' "$WORK/raw.out" | tr -s ' \t\n' ' '))"
  else
    note "the job: pid $JP_PID, state $(lc_field "$WORK/raw.out" state), runs $(lc_field "$WORK/raw.out" runs), last exit code $(lc_field "$WORK/raw.out" 'last exit code'); the job's own account of its pid: $(kv "$WORK/job.txt" 'job pid')"
  fi
  note "the job saw: uid $(kv "$WORK/job.txt" uid), launchctl managername $(kv "$WORK/job.txt" managername), /dev/tty: $(kv "$WORK/job.txt" dev-tty), user keychains: $(kv "$WORK/job.txt" keychains), find-identity: $(kv "$WORK/job.txt" identity)"
  [ -n "$JP_PID" ] || { jp_end; conclude "jobprobe: no pid of the job, R1 form $JP_FORM"; }

  # -- P9 (early, while the file is new): who owns the job's standard output (R10)
  sudo_raw stat -f '%u %Su %Sp' "$JP_LOGDIR/job.out" > /dev/null
  _own=$(sed -n 1p "$WORK/raw.out")
  case "${_own%% *}" in
    "$JP_UID") _ow="as the account ($ACCT)" ;;
    0) _ow="as root" ;;
    *) _ow="not determined" ;;
  esac
  note "R10: StandardOutPath file: owner and mode \"${_own:-could not extract}\": launchd opened it $_ow (the directory is the account's, mode 0700)"

  # -- P4: procinfo of the job, its sleeps and this shell (R5)
  say "== procinfo (R5)"
  sudo_raw launchctl procinfo "$JP_PID" > /dev/null; cp "$WORK/raw.out" "$WORK/pi.job"
  sudo_raw launchctl procinfo "$$" > /dev/null; cp "$WORK/raw.out" "$WORK/pi.me"
  jp_r5 "the job's sh" "$WORK/pi.job"
  if [ -n "$JP_SLEEP" ]; then
    sudo_raw launchctl procinfo "$JP_SLEEP" > /dev/null; cp "$WORK/raw.out" "$WORK/pi.sleep"
    jp_r5 "the job's sleep" "$WORK/pi.sleep"
  else
    note "R5: the job's sleep: no pid to read"
  fi
  if [ -n "$JP_FOREIGN" ]; then
    sudo_raw launchctl procinfo "$JP_FOREIGN" > /dev/null; cp "$WORK/raw.out" "$WORK/pi.foreign"
    jp_r5 "the job's ad hoc signed sleep" "$WORK/pi.foreign"
  else
    note "R5: the job's ad hoc signed sleep: no pid to read"
  fi
  jp_audit

  # -- P7: the TCC directory, in this shell, in form (ii), in the job (R6)
  _tcc='/Library/Application Support/com.apple.TCC/'
  ls "$_tcc" > "$WORK/tcc.me" 2>&1
  _me_rc=$?
  raw_rec "ls '$_tcc' (this shell)" "$WORK/tcc.me" "$_me_rc"
  as_acct_in asuser 'ls "/Library/Application Support/com.apple.TCC/"' < /dev/null > "$WORK/tcc.ii" 2>&1
  _ii_rc=$?
  text_filter < "$WORK/tcc.ii" > "$WORK/tcc.ii.f"
  raw_rec "ls '$_tcc' (the account in form (ii))" "$WORK/tcc.ii.f" "$_ii_rc"
  _job_rc=$(kv "$WORK/job.txt" tcc-ls-exit)
  if [ "$_me_rc" = 0 ] && [ -n "$_job_rc" ] && [ "$_job_rc" != 0 ]; then
    _tv="this shell lists it and the job does not: the job carries no grant of the terminal (shown)"
  else
    _tv="not shown (it differs only where this shell lists the directory and the job does not; R5 decides)"
  fi
  note "R6: ls of the TCC directory: exit $_me_rc in this shell, $_ii_rc in form (ii), ${_job_rc:-no exit read} in the job: $_tv"

  # -- P5: the readings for the process check (R3, R4)
  say "== the processes of $ACCT (R3, R4)"
  jp_p5

  # -- P6: the end, in cleanup's order
  say "== the end"
  sudo_raw launchctl bootout "user/$JP_UID/$JP_LABEL" > /dev/null
  note "reading: bootout of the service ended with $? ($(why "$WORK/raw.out"))"
  sudo_raw launchctl print "user/$JP_UID/$JP_LABEL" > /dev/null
  note "reading: print of the service after its bootout: exit $? (expected: not 0, no such service)"
  sudo_raw launchctl bootout "user/$JP_UID" > /dev/null
  note "reading: bootout of user/$JP_UID ended with $?"
  take_look "at once after the bootout of the domain"
  for t in 3 6 9; do sleep 3; take_look "$t s after the bootout of the domain"; done
  sudo_raw launchctl print "user/$JP_UID" > /dev/null
  note "reading: print of user/$JP_UID ended with $? (once)"
  take_look "right after that print"

  # -- P8: the notification, and what the background items list holds (R7)
  say "== background items (R7)"
  jp_ask_reading "R7: a notification \"Background Items Added\" appeared" "Did a notification \"Background Items Added\" appear while this ran? y or n:"
  sudo_raw sfltool dumpbtm > /dev/null
  _brc=$?
  grep -i procession "$WORK/raw.out" > "$WORK/btm.lines"
  if [ "$_brc" != 0 ]; then
    note "R7: sfltool dumpbtm ended with $_brc (see the record)"
  elif [ -s "$WORK/btm.lines" ]; then
    note "R7: sfltool dumpbtm names procession in $(wc -l < "$WORK/btm.lines" | tr -d ' ') lines after the end (a finding: something stays):"
    quote "$WORK/btm.lines"
  else
    note "R7: sfltool dumpbtm names nothing of procession after the end"
  fi

  # -- what the probe left, then the clean-up, then what that left
  acct_scan "$WORK/jp-end.cls"
  if [ -n "$(class_pids "$WORK/jp-end.cls")" ]; then
    differ "processes of $ACCT are left after the end of the probe:"
    class_lines "$WORK/jp-end.cls" rest > "$WORK/jp-end.lines"
    quote_acct "$WORK/jp-end.lines"
  else
    ok "no process of $ACCT is left after the end of the probe (apart from the agents of its domain)"
  fi
  _was=$JP_DIR
  jp_end
  if sudo test -e "$_was"; then differ "the probe's directory $_was is still there"; else ok "the probe's directory under /var/run is gone"; fi
  if sudo launchctl print "user/$JP_UID/$JP_LABEL" > /dev/null 2>&1; then differ "the service $JP_LABEL is still in user/$JP_UID"; else ok "the service $JP_LABEL is not in user/$JP_UID"; fi
  if as_acct_in sudo '[ ! -e "$HOME/jobprobe" ]' < /dev/null > /dev/null 2>&1; then ok "the directory jobprobe of $ACCT is gone"; else differ "the directory jobprobe of $ACCT is still there"; fi
  acct_scan "$WORK/jp-fin.cls"
  agents_report "$WORK/jp-fin.cls" "at the end (not a difference)"
  conclude "jobprobe: R1 loaded by form $JP_FORM"
}
