#!/bin/sh
# Runs one step inside the container and ends its output with the result line the driver reads:
#   sh /ci/inside/step.sh [--timeout SECONDS] NAME COMMAND [ARGUMENT...]
#   sh /ci/inside/step.sh --stop     stops what the running steps started, and every process of the builder
# Standard error is joined to standard output here, inside, so that the lines are in the order they were written and the result
# line is the last one. The driver (run.sh, through result_rc in lib.sh) takes the step's exit code from that line and treats a
# log that does not end with it as a step that did not finish. The name must be the one the driver expects.
# With --timeout, a step still running after SECONDS is stopped here, inside, so that the container serves the next step: TERM
# to the command, everything below it and every process of the builder, KILL to what is left GRACE seconds later. The log then
# says so (a CI-LINUX-TIMEOUT line) and the result line has rc=124.
# Needs ps, pgrep, awk, mktemp, sleep; runs on the Mac too (tests/run-tests.sh).
set -u
# The account whose processes a stopped step ends with its own. CI_STEP_BUILDER is for the script's tests, which run it on a
# machine that has accounts of its own: they name one that nobody has, so that no process of a person is ended.
BUILDER=${CI_STEP_BUILDER:-builder}
GRACE=${CI_STEP_GRACE:-10}
STATE_ROOT=${TMPDIR:-/tmp}
usage() { echo "usage: sh step.sh [--timeout SECONDS] NAME COMMAND [ARGUMENT...]  |  sh step.sh --stop"; exit 2; }

# pid_ppid: one line PID PPID per process, from /proc where there is one, else from ps.
pid_ppid() {
  if [ -r /proc/self/stat ]; then
    for f in /proc/[0-9]*/stat; do
      line=
      read -r line 2>/dev/null < "$f" || [ -n "$line" ] || continue
      # pid (comm) state ppid ...: comm may hold spaces and parentheses, so the fields are taken after the last ") ".
      # shellcheck disable=SC2086
      set -- ${line##*) }
      echo "${line%% *} ${2:-}"
    done
  else
    ps -e -o pid= -o ppid= 2>/dev/null
  fi
}
# below PID: PID and every process below it (PID alone where the processes cannot be listed).
below() {
  { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; } || return 0
  echo "$1"
  pid_ppid | awk -v root="$1" '
    { parent[$1] = $2 }
    END {
      keep[root] = 1; more = 1
      while (more) { more = 0; for (p in parent) if (!(p in keep) && (parent[p] in keep)) { keep[p] = 1; more = 1 } }
      for (p in keep) if (p != root) print p
    }'
}
# targets ROOT...: the processes below each ROOT, and the builder's.
targets() {
  for r in "$@"; do below "$r"; done
  pgrep -u "$BUILDER" 2>/dev/null
}
# stop_all ROOT...: TERM, then KILL to what is left after GRACE seconds.
stop_all() {
  for p in $(targets "$@"); do kill -TERM "$p" 2>/dev/null; done
  n=0
  while [ "$n" -lt "$GRACE" ] && [ -n "$(targets "$@")" ]; do sleep 1; n=$((n + 1)); done
  for p in $(targets "$@"); do kill -KILL "$p" 2>/dev/null; done
}

if [ "${1:-}" = --stop ]; then
  [ "$#" = 1 ] || usage
  roots=$(cat "$STATE_ROOT"/ci-step.*/pid 2>/dev/null | tr '\n' ' ')
  # shellcheck disable=SC2086
  stop_all $roots
  echo "stopped the running steps (${roots:-none found}) and every process of $BUILDER"
  exit 0
fi

limit=0
if [ "${1:-}" = --timeout ]; then
  [ "$#" -ge 2 ] || usage
  limit=$2; shift 2
  case "$limit" in ''|*[!0-9]*) usage ;; esac
fi
name=${1:-}
[ -n "$name" ] || usage
shift
[ "$#" -ge 1 ] || usage
state=$(mktemp -d "$STATE_ROOT/ci-step.XXXXXX") || { echo "cannot make a directory in $STATE_ROOT"; echo; echo "CI-LINUX-RESULT step=$name rc=2"; exit 2; }

# The watchdog looks once a second and ends by itself within a second of the command; it is never killed (a kill can come
# before it is ready). Its output goes nowhere, so that it holds no pipe open; what it has to say is written to the state.
watch=
if [ "$limit" -gt 0 ]; then
  (
    n=0 root=
    while [ "$n" -lt "$limit" ]; do
      sleep 1
      [ -d "$state" ] || exit 0
      [ -n "$root" ] || root=$(cat "$state/pid" 2>/dev/null)
      if [ -n "$root" ] && ! kill -0 "$root" 2>/dev/null; then exit 0; fi
      n=$((n + 1))
    done
    {
      echo
      echo "CI-LINUX-TIMEOUT step=$name limit=$limit"
      echo "timeout: the step ran past its limit of $limit s; stopped inside the container (TERM, then KILL after $GRACE s)"
    } > "$state/timeout.txt"
    : > "$state/timed-out"
    stop_all "$root"
  ) >/dev/null 2>&1 &
  watch=$!
fi
# The command with its own pid written down, so that the watchdog knows where its processes begin.
sh -c 'echo "$$" > "$0"; exec "$@"' "$state/pid" "$@" 2>&1
rc=$?
if [ -f "$state/timed-out" ]; then
  wait "$watch"
  cat "$state/timeout.txt"
  rc=124
fi
rm -rf "$state"
# An empty line first: the command's last line may have no newline, and the result line must stand alone.
echo
echo "CI-LINUX-RESULT step=$name rc=$rc"
exit "$rc"
