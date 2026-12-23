# What ci/runner/account-trial.sh reads from text, with no Mac and no account needed: sourced by that script and by
# ci/hand-test/tests/account-trial-parse-test.sh, which runs it here against sample text. Plain sh, awk, sed and grep, with
# what macOS and Linux both have (no GNU-only option: BSD sed has no `\|`, BSD awk no IGNORECASE).

# -- the agents of the account's launchd domain --------------------------------------------------------------------------------
# Form (ii) of the script (sudo launchctl asuser) brings up the account's own launchd domain, user/UID, and with it macOS starts
# per-user agents that run as the account. They are the system's, not the trial's: ending them only makes launchd start them
# again, so they must not stop `trial` and must not be ended in a loop. A process of the account is such an agent where ALL hold:
#   its parent is pid 1;
#   the name of its executable is on AGENT_NAMES (the programs a Mac showed on 2026-12-22, containermanagerd in full);
#   where ps gives an absolute path for it, the path lies under /usr/sbin/, /usr/libexec/ or /System/ (and has no /../).
# WHY A LIST AND NOT A RULE: the account can load a job of its own into its domain under any label, and such a job has parent 1
# too, so no rule on the parent, the label or the user lets the system's programs through and keeps the account's own out.
# Only named system programs are let through, from a system directory; the list grows by what a Mac shows. A process that
# is named like an agent and fails the parent or the path test is a "lookalike": it is treated as any other process, and said
# to be one.
AGENT_NAMES='distnoted mdbulkimport cfprefsd pkd lsd trustd secd containermanagerd'

# proc_class: reads lines `PID PPID PATH` (ps -o pid= -o ppid= -o comm=; PATH may hold spaces and is the rest of the line) and
# writes one line for each: `CLASS PID PPID PATH`, CLASS being agent, lookalike (a TAB and the reason follow the path) or other.
proc_class() {
  awk -v names="$AGENT_NAMES" '
    BEGIN { n = split(names, a, " "); for (i = 1; i <= n; i++) known[a[i]] = 1 }
    NF >= 3 {
      pid = $1; ppid = $2; path = $0
      sub(/^[ \t]*[0-9]+[ \t]+[0-9]+[ \t]+/, "", path)
      base = path
      sub(/.*\//, "", base)
      if (!(base in known)) { print "other", pid, ppid, path; next }
      why = ""
      if (ppid != 1) why = "its parent is " ppid ", not 1"
      else if (substr(path, 1, 1) == "/") {
        if (index(path, "/../") || !(index(path, "/usr/sbin/") == 1 || index(path, "/usr/libexec/") == 1 || index(path, "/System/") == 1)) {
          why = "its path is not under /usr/sbin/, /usr/libexec/ or /System/"
        }
      }
      if (why == "") print "agent", pid, ppid, path
      else print "lookalike", pid, ppid, path "\t" why
    }'
}

# class_pids FILE: the pids of every process of a classified FILE that is no agent (other and lookalike), one each.
class_pids() { awk '$1 == "other" || $1 == "lookalike" { print $2 }' "$1"; }

# class_lines FILE agent|rest: the processes of the classified FILE, one line each: pid, parent, path (and why, for a lookalike).
class_lines() {
  awk -v want="$2" '
    { cls = $1; pid = $2; ppid = $3; rest = $0
      sub(/^[^ ]+ +[0-9]+ +[0-9]+ +/, "", rest)
      split(rest, p, "\t")
      if (want == "agent" && cls != "agent") next
      if (want == "rest" && cls == "agent") next
      line = "pid " pid ", parent " ppid ", " p[1]
      if (cls == "lookalike") line = line " (named like an agent, but not one: " p[2] ")"
      print line }' "$1"
}

# class_summary FILE: one line, for the readings: `agents: distnoted(pid 12, parent 1), ...; others: none`.
class_summary() {
  awk '
    { cls = $1; pid = $2; ppid = $3; rest = $0
      sub(/^[^ ]+ +[0-9]+ +[0-9]+ +/, "", rest)
      split(rest, p, "\t")
      base = p[1]
      sub(/.*\//, "", base)
      item = base "(pid " pid ", parent " ppid ")"
      if (cls == "agent") a = a (a == "" ? "" : ", ") item
      else {
        if (cls == "lookalike") item = item " [named like an agent, but not one: " p[2] "]"
        o = o (o == "" ? "" : ", ") item
      }
    }
    END { print "agents: " (a == "" ? "none" : a) "; others: " (o == "" ? "none" : o) }' "$1"
}

# -- what launchctl procinfo says -------------------------------------------------------------------------------------------------
# The output of `launchctl procinfo PID` holds a group "audit info" with, among others, the lines "session id", "uid" and
# "flags" (seen on macOS 27.3, 2026-12-22: `session id 100015`, `uid 501`, `flags has_graphic_access, has_tty, ...`; the flags
# empty for a process of form (ii)), and the lines "responsible pid" and a responsible path. Whether a `=` or `:` stands
# between a name and its value is not known to this script, so every line is read as: the name, anything that is no digit,
# the value.

# audit_read FILE: `SESSION|UID|FLAGS` of the audit info of procinfo's output in FILE; a part not found is empty. The group is
# the lines below a line with "audit info", as far as they are indented deeper than it. Where there is no such group, the first line
# with "session id", "asid" or "audit session" gives the session.
audit_read() {
  awk '
    function lead(s,   t) { t = s; sub(/[^ \t].*$/, "", t); return length(t) }
    function num(s) { if (match(s, /0x[0-9a-f]+|[0-9]+/)) return substr(s, RSTART, RLENGTH); return "" }
    function after(s, re) { if (!match(s, re)) return ""; return substr(s, RSTART + RLENGTH) }
    BEGIN { sidre = "(session[ _-]*id|asid)"; anyre = "(session[ _-]*id|asid|audit[ _-]*session)" }
    { raw = $0; l = tolower($0) }
    ingrp && l ~ /[^ \t]/ && lead(raw) <= hind { ingrp = 0 }
    l ~ /audit info/ && !seen { ingrp = 1; seen = 1; hind = lead(raw); next }
    ingrp {
      if (l ~ ("^[ \t]*" sidre) && gs == "") gs = num(after(l, sidre))
      else if (l ~ /^[ \t]*uid/ && gu == "") gu = num(after(l, "uid"))
      else if (l ~ /^[ \t]*flags/ && !gfl) { gfl = 1; gf = after(l, "flags"); sub(/^[ \t=:]*/, "", gf); sub(/[ \t]*$/, "", gf) }
    }
    l ~ anyre && as == "" { as = num(after(l, anyre)) }
    END { print (gs != "" ? gs : as) "|" gu "|" gf }' "$1"
}

# audit_raw FILE: the lines of procinfo's output that hold audit, session, asid or responsible, and no other, trimmed, at most 30.
audit_raw() {
  grep -iE 'audit|session|asid|responsible' "$1" 2> /dev/null | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//' | head -n 30
}

# resp_read FILE: `PID|LINES`: the number after "responsible pid" (empty where there is none) and the lines with "responsible",
# trimmed and joined by "; " (at most 3).
resp_read() {
  awk '
    { l = tolower($0) }
    l ~ /responsible/ {
      t = $0; sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t)
      if (n < 3) { lines = lines (n ? "; " : "") t; n++ }
      if (pid == "" && l ~ /responsible[ _-]*pid/) {
        s = l; sub(/.*responsible[ _-]*pid/, "", s)
        if (match(s, /[0-9]+/)) pid = substr(s, RSTART, RLENGTH)
      }
    }
    END { print pid "|" lines }' "$1"
}

# -- what launchctl print, codesign and the probe's own lines say (jobprobe) -----------------------------------------------------
# MODELLED, NOT MEASURED: no agent has seen these on a Mac. The shapes below are what launchctl print(1) and the designer's notes
# lead to; the record of the Mac run replaces the sample text of the test, and where the Mac prints something else the lines of
# the record show it (every reading also keeps the whole output).

# lc_field FILE NAME: the value of the first line `NAME = value` (leading blanks ignored) in the output of `launchctl print
# user/UID/LABEL`, empty where there is none. Names with blanks work (`last exit code`).
lc_field() {
  awk -v want="$2" '
    { t = $0; sub(/^[ \t]+/, "", t) }
    index(t, want " = ") == 1 { v = substr(t, length(want) + 4); sub(/[ \t]+$/, "", v); print v; exit }' "$1"
}

# lc_services FILE: the services of the output of `launchctl print user/UID` that have a pid, one `PID LABEL` each. They stand in
# the block `services = {` as lines `PID STATUS LABEL`, the pid being - for a service that does not run.
lc_services() {
  awk '
    /^[ \t]*services = \{/ { inblk = 1; next }
    inblk && /^[ \t]*\}/ { inblk = 0 }
    inblk && $1 ~ /^[0-9]+$/ && NF >= 3 { print $1, $3 }' "$1"
}

# kv FILE KEY: the value of the first line `KEY: value` of what the probe's own script printed, empty where there is none.
kv() { sed -n "s/^$2: //p" "$1" 2> /dev/null | head -n 1; }

# under_system PATH: whether PATH lies under /System/Library/, /usr/libexec/ or /usr/sbin/, with no /../ (point 3 of the design).
under_system() {
  case "$1" in
    *"/../"*) return 1 ;;
    /System/Library/*|/usr/libexec/*|/usr/sbin/*) return 0 ;;
  esac
  return 1
}

# job_plist LABEL PROBE_SH LOGDIR HOMEDIR [limit]: the plist of the probe job on standard output. The keys are the ones the runner's
# start will use (SessionCreate, ProcessType Background, LaunchOnlyOnce, RunAtLoad, no UserName, no KeepAlive, output files in a
# directory of the account), so that what is read on it holds for that form; `limit` adds LimitLoadToSessionType Background.
job_plist() {
  cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>$1</string>
	<key>ProgramArguments</key>
	<array>
		<string>/bin/sh</string>
		<string>$2</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>LaunchOnlyOnce</key>
	<true/>
	<key>SessionCreate</key>
	<true/>
	<key>ProcessType</key>
	<string>Background</string>
	<key>ExitTimeOut</key>
	<integer>30</integer>
	<key>EnvironmentVariables</key>
	<dict>
		<key>HOME</key>
		<string>$4</string>
		<key>PATH</key>
		<string>/usr/bin:/bin:/usr/sbin:/sbin</string>
	</dict>
	<key>StandardOutPath</key>
	<string>$3/job.out</string>
	<key>StandardErrorPath</key>
	<string>$3/job.err</string>
PLIST
  if [ "${5:-}" = limit ]; then
    printf '\t<key>LimitLoadToSessionType</key>\n\t<string>Background</string>\n'
  fi
  printf '</dict>\n</plist>\n'
}

# text_filter: what the account wrote reaches the person's terminal only through this (tab, newline and printable ASCII stay).
text_filter() { LC_ALL=C tr -cd '\11\12\40-\176'; }
