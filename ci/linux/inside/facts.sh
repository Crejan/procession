#!/bin/sh
# Prints what this Linux is, one `FACT name=value` line each; run.sh copies these lines into the result file. Changes nothing.
# A fact that cannot be read is written as "unknown (why)", never left out and never guessed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/common.sh"

# fact NAME COMMAND...: the first line of what the command prints, or that it could not be read.
fact() {
  name=$1; shift
  if value=$("$@" 2>&1); then
    value=$(printf '%s\n' "$value" | head -n 1)
    [ -n "$value" ] || value="unknown (the command printed nothing)"
  else
    value="unknown ($(printf '%s\n' "$value" | head -n 1))"
  fi
  echo "FACT $name=$value"
}
os_name() { sed -n 's/^PRETTY_NAME="\{0,1\}\([^"]*\)"\{0,1\}$/\1/p' /etc/os-release; }
debian_version() { cat /etc/debian_version; }
mem_total() { awk '/^MemTotal:/ { print $2 " " $3 }' /proc/meminfo; }
caps() { awk '/^CapEff:/ { print $2 }' /proc/self/status; }
work_space() { df -P -h "$WORK" | awk 'NR==2 { print $4 " free of " $2 " on " $1 " (" $6 ")" }'; }
root_space() { df -P -h / | awk 'NR==2 { print $4 " free of " $2 " on " $1 }'; }
pid1() { tr '\0' ' ' < /proc/1/cmdline; echo; }
journal() { if command -v journalctl >/dev/null 2>&1; then echo "journalctl is installed (no journald runs here)"; else echo "no journalctl"; fi; }
# a3-run-cross.sh runs its test from a directory it makes in /run: say whether a program there can run.
run_exec() {
  f=$(mktemp /run/ci-exec-proof.XXXXXX) || { echo "unknown (cannot write in /run)"; return 0; }
  printf '#!/bin/sh\necho ran\n' > "$f"; chmod 0755 "$f"
  if [ "$("$f" 2>/dev/null)" = ran ]; then echo "a program in /run runs"; else echo "a program in /run does NOT run (noexec?): a3-run-cross.sh will fail to start its test"; fi
  rm -f "$f"
}

fact kernel uname -sr
fact architecture uname -m
fact os os_name
fact debian-version debian_version
fact host-name hostname
fact processors nproc
fact memory mem_total
fact space-work work_space
fact space-root root_space
fact pid-1 pid1
fact capabilities-of-root caps
fact journal journal
fact run-exec run_exec
fact builder id "$BUILDER"
fact rustc as_builder "rustc --version"
fact cargo as_builder "cargo --version"
fact clippy as_builder "cargo clippy --version"
fact cargo-target-dir as_builder 'echo "${CARGO_TARGET_DIR:-not set}"'
fact cc cc --version
fact git git --version
fact ssh ssh -V
fact openssl openssl version
fact sudo sudo -V
fact restic restic version
fact node node --version
fact rsyslogd rsyslogd -v
