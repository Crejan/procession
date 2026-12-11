#!/bin/sh
# Helpers of run.sh (the driver on the Mac). Sourced (`. "$HERE/lib.sh"`), never run. It only defines things; it changes
# nothing when sourced. Everything in here runs without the `container` tool and is exercised by tests/run-tests.sh.
# Needs POSIX sh and: git, grep, sed, awk, tail, cksum, wc, tr, sleep, ps, df.

# The line every step inside the container ends with (inside/step.sh prints it): the step's name and its exit code.
# The driver reads the result of a step from this line, not from the exit code of `container exec`.
RESULT_MARK=CI-LINUX-RESULT

# stop: a precondition is missing or a step that the rest depends on failed; nothing after this is meaningful. Exit code 2,
# so that "could not run" is told from "ran and a step failed" (1).
stop() { echo "STOP: $*" >&2; exit 2; }

# show_file HOW FILE: the whole of what a step printed and how it ended ("exit code 3", or why there is no exit code),
# indented, so that the cause is on the screen. Never an empty reason: a step that printed nothing is said to have.
show_file() {
  echo "    ended with: $1"
  if [ -s "$2" ]; then sed 's/^/    | /' "$2"; else echo "    | (it printed nothing)"; fi
}

# result_rc LOG NAME: prints the exit code the step NAME reported, taken from the LAST non-empty line of LOG, which must be
# exactly `CI-LINUX-RESULT step=NAME rc=<number>`. Returns 1 (and prints nothing) if that line is not the last one: a step
# whose output ends otherwise did not finish, whatever `container exec` said.
result_rc() {
  [ -f "$1" ] || return 1
  last=$(grep -v '^[[:space:]]*$' "$1" | tail -n 1 | tr -d '\r')
  case "$last" in
    "$RESULT_MARK step=$2 rc="*) ;;
    *) return 1 ;;
  esac
  rc=${last#"$RESULT_MARK step=$2 rc="}
  case "$rc" in ''|*[!0-9]*) return 1 ;; esac
  printf '%s\n' "$rc"
}

# skipped_lines LOG: the lines of a test log that say SKIPPED (a test that did not run), with their line numbers. The strict
# switches turn every SKIPPED that has one into a failure; what is left has no switch, and the summary names it.
skipped_lines() { grep -n 'SKIPPED' "$1" 2>/dev/null; }

# valid_rust_version V: three numbers with dots (1.97.0). A channel name (stable) is refused: it would not name one toolchain.
valid_rust_version() {
  case "$1" in ''|*[!0-9.]*|.*|*.|*..*) return 1 ;; esac
  [ "$(printf '%s' "$1" | tr -cd '.' | wc -c | tr -d ' ')" = 2 ]
}
# valid_count N: a whole number above zero.
valid_count() { case "$1" in ''|*[!0-9]*|0*) return 1 ;; esac; return 0; }
# valid_size S: a whole number above zero with an optional unit letter (8g, 60G, 2048M), as the tool's --memory and -s take.
valid_size() {
  case "$1" in
    *[KMGTkmgt]) valid_count "${1%?}" ;;
    *) valid_count "$1" ;;
  esac
}

# image_tag RUST_VERSION CONTAINERFILE: the image's name. It carries the Rust version and a checksum of the Containerfile, so
# that an image built from another Containerfile or for another toolchain never has this name.
image_tag() {
  sum=$(cksum < "$2" | awk '{print $1}') || return 1
  case "$sum" in ''|*[!0-9]*) return 1 ;; esac
  printf 'procession-linux-ci:rust-%s-c%s\n' "$1" "$sum"
}

# checkout_state CHECKOUT: sets TOP (the top of the work tree), COMMIT (the full commit of HEAD), DIRTY (the number of tracked
# files that differ from HEAD) and UNTRACKED (the number of untracked files that are not ignored). Reads only.
checkout_state() {
  TOP=$(git -C "$1" rev-parse --show-toplevel 2>/dev/null) || return 1
  COMMIT=$(git -C "$1" rev-parse --verify HEAD 2>/dev/null) || return 1
  case "$COMMIT" in ''|*[!0-9a-f]*) return 1 ;; esac
  # (grep -c prints 0 and exits 1 when it counts nothing: that is a count, not a failure.)
  DIRTY=$(git -C "$1" status --porcelain --untracked-files=no | grep -c .) || :
  UNTRACKED=$(git -C "$1" ls-files --others --exclude-standard | grep -c .) || :
  case "$DIRTY$UNTRACKED" in ''|*[!0-9]*) return 1 ;; esac
  return 0
}

# stage_bundle CHECKOUT FILE: writes HEAD of the checkout, with its history, as a git bundle to FILE. The checkout is only
# read. This is how the checkout gets into the container: as a commit, never as files, so target/ and everything else that is
# not committed stays out, and the clone inside has a real .git directory (a linked work tree has a .git FILE, which the
# workspace's scripts refuse).
stage_bundle() {
  git -C "$1" bundle create "$2" HEAD >/dev/null 2>&1 || return 1
  [ -s "$2" ]
}

# The steps that run inside the container, in the order of a run with --full. `--only STEP` takes one of these.
INSIDE_STEPS="prepare fetch test-umask-022 test-umask-002 test-umask-077 clippy clippy-sets pact-guard probe-test-verbs player-service reserve-engine admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt admin-root package collect"
# The steps only --full runs (package also with --package). Every other step is in every run.
FULL_ONLY="test-umask-002 test-umask-077 clippy-sets probe-test-verbs reserve-engine package"
# part_of_run STEP FULL PACKAGE: whether a run with --full (1 or 0) and --package (1 or 0) has the step.
part_of_run() {
  case " $FULL_ONLY " in *" $1 "*) ;; *) return 0 ;; esac
  [ "$2" = 1 ] && return 0
  [ "$1" = package ] && [ "$3" = 1 ]
}
# step_script STEP: the script of inside/ and its arguments for that step, as words (none has a space). Returns 1 for a name
# that is not a step. prepare takes the commit, the Rust version and the cache mode from COMMIT, RUST and CACHE_MODE. This is
# the one place that says which script a step is; the run, `--only` and the record of commands all read it.
step_script() {
  case "$1" in
    prepare) echo "prepare.sh ${COMMIT:-} ${RUST:-} ${CACHE_MODE:-fresh}" ;;
    fetch|clippy|clippy-sets|pact-guard|probe-test-verbs|player-service|reserve-engine) echo "user-step.sh $1" ;;
    test-umask-022|test-umask-002|test-umask-077) echo "user-step.sh test ${1#test-umask-}" ;;
    admin-check|admin-undo|syslog|stage-a1|stage-a2|stage-a3|stage-a-undo|usher-linux-rt|admin-root|package|collect) echo "root-step.sh $1" ;;
    *) return 1 ;;
  esac
}
# The line with which a step inside says the exact command it ran (inside/common.sh, say_command), so that it can be
# repeated by hand in a kept container. commands_of LOG: those commands, one per line.
COMMAND_MARK=CI-LINUX-COMMAND
commands_of() { sed -n "s/^$COMMAND_MARK //p" "$1" 2>/dev/null; }
# The line with which a step inside says that what it was to test did not run although the command passed (inside/common.sh,
# say_skip). skip_reason LOG: the first such reason; empty if the step skipped nothing.
SKIP_MARK=CI-LINUX-SKIP
skip_reason() { sed -n "s/^$SKIP_MARK //p" "$1" 2>/dev/null | head -n 1; }

# -- the record of the steps: one line per step, NAME<TAB>STATUS<TAB>RC<TAB>LOG -------------------------------------------
# STATUS is PASS, SKIP, FAIL or NOT-RUN. RC is the step's own exit code, or the reason there is none (for SKIP: why).
record_step() { printf '%s\t%s\t%s\t%s\n' "$2" "$3" "$4" "$5" >> "$1"; }
# status_of TABLE NAME: the status recorded for a step; empty if it has none.
status_of() { awk -F '\t' -v n="$2" '$1==n { print $2 }' "$1" | tail -n 1; }
# all_passed TABLE EXPECTED...: true only if every EXPECTED step has a line and every line says PASS. A step that is missing
# from the table counts as not passed (a run that was cut short is not a pass).
all_passed() {
  table=$1; shift
  [ -f "$table" ] || return 1
  for name in "$@"; do
    [ "$(status_of "$table" "$name")" = PASS ] || return 1
  done
  ! awk -F '\t' '$2!="PASS" { found=1 } END { exit found?0:1 }' "$table"
}
# only_skipped TABLE EXPECTED...: true if every EXPECTED step has a line, every line says PASS or SKIP, and one says SKIP.
only_skipped() {
  table=$1; shift
  [ -f "$table" ] || return 1
  for name in "$@"; do
    case "$(status_of "$table" "$name")" in PASS|SKIP) ;; *) return 1 ;; esac
  done
  awk -F '\t' '$2!="PASS" && $2!="SKIP" { other=1 } $2=="SKIP" { skip=1 } END { exit (skip && !other)?0:1 }' "$table"
}
# print_steps TABLE: the table as text, for the result file and the screen.
print_steps() {
  awk -F '\t' '{ printf "%-8s %-18s %s\n", $2, $1, ($2=="PASS" ? "" : "(" $3 ")") }' "$1"
}

# -- step limits ----------------------------------------------------------------------------------------------------------
# step_timeout STEP: the default limit of a step in seconds, generous against the measured times (README.md, "Step limits").
step_timeout() {
  case "$1" in
    unpack|syslog|collect) echo 300 ;;
    start|copy-in|copy-out|cleanup|prepare|admin-undo|stage-a2|stage-a-undo) echo 600 ;;
    fetch|test-umask-002|test-umask-077|clippy|pact-guard|player-service|admin-check|stage-a1|stage-a3|usher-linux-rt) echo 1800 ;;
    probe-test-verbs) echo 2400 ;;
    image|test-umask-022|clippy-sets|admin-root|package) echo 3600 ;;
    reserve-engine) echo 7200 ;;
    *) return 1 ;;
  esac
}
# valid_timeout STEP=SECONDS: what --timeout takes.
valid_timeout() {
  case "$1" in *=*) ;; *) return 1 ;; esac
  step_timeout "${1%%=*}" >/dev/null && valid_count "${1#*=}"
}
# limit_of STEP: the limit in seconds, the last of TIMEOUTS (words STEP=SECONDS, from --timeout) that names it, else the default.
limit_of() {
  found=
  for t in ${TIMEOUTS:-}; do case "$t" in "$1="*) found=${t#*=} ;; esac; done
  if [ -n "$found" ]; then echo "$found"; else step_timeout "$1"; fi
}
# The line inside/step.sh writes when it stopped a step at its limit. timeout_line LOG: that line; empty if there is none.
TIMEOUT_MARK=CI-LINUX-TIMEOUT
timeout_line() { grep "^$TIMEOUT_MARK " "$1" 2>/dev/null | head -n 1; }

# run_limited SECONDS COMMAND...: the command in the background, waited for. Past SECONDS it gets TERM, and KILL 10 s later.
# Returns the command's exit code, or 124 if it was stopped. While it runs, CHILD is its pid and WATCH the watchdog's, so
# that a trap can end both. A script's trap for INT, TERM and HUP calls `signalled STATUS`: a signal that comes while the
# child is started waits until CHILD records it. The watchdog looks once a second and ends by itself within a second of the
# command; it is never killed (a kill can come before it is ready), and its output goes nowhere, so that it holds no pipe of
# the caller open.
STARTING='' HELD=''
signalled() { if [ -n "$STARTING" ]; then HELD=$1; else exit "$1"; fi; }
run_limited() {
  rl_limit=$1; shift
  rl_start=$(date +%s)
  STARTING=1
  "$@" 3>&- 4>&- &
  CHILD=$!
  STARTING=
  [ -z "$HELD" ] || exit "$HELD"
  (
    n=0
    while [ "$n" -lt "$rl_limit" ]; do sleep 1; kill -0 "$CHILD" 2>/dev/null || exit 0; n=$((n + 1)); done
    kill -TERM "$CHILD" 2>/dev/null
    n=0
    while [ "$n" -lt 10 ] && kill -0 "$CHILD" 2>/dev/null; do sleep 1; n=$((n + 1)); done
    kill -KILL "$CHILD" 2>/dev/null
  ) >/dev/null 2>&1 3>&- 4>&- &
  WATCH=$!
  wait "$CHILD"; rl_rc=$?
  CHILD='' WATCH=''
  if [ "$rl_rc" -gt 128 ] && [ $(( $(date +%s) - rl_start )) -ge "$rl_limit" ]; then return 124; fi
  return "$rl_rc"
}

# -- the build cache --------------------------------------------------------------------------------------------------------
# The layout of what lies on the cache volume (inside/cache.sh). Raised when that changes: every older cache is then unused.
CACHE_LAYOUT=1
CACHE_PREFIX=procession-ci-cache-
# cache_key IMAGE DIGEST CARGO_LOCK_SUM: the text a cache volume is made for. inside/cache.sh compares it whole.
cache_key() {
  printf 'procession-linux-ci cache layout %s\nimage %s\nimage-digest %s\ncargo-lock %s\n' "$CACHE_LAYOUT" "$1" "$2" "$3"
}
# cache_name < KEY: the volume's name, from the cksum CRC of the key text.
cache_name() {
  crc=$(cksum | awk '{print $1}')
  case "$crc" in ''|*[!0-9]*) return 1 ;; esac
  printf '%s%s\n' "$CACHE_PREFIX" "$crc"
}
# image_digest FILE: the first sha256 digest in what `container image inspect` printed.
image_digest() {
  d=$(grep -o 'sha256:[0-9a-f]\{64\}' "$1" 2>/dev/null | head -n 1)
  [ -n "$d" ] && printf '%s\n' "$d"
}
# lock_sum CHECKOUT COMMIT: cksum (CRC and length) of the commit's Cargo.lock, not the work tree's.
lock_sum() {
  git -C "$1" cat-file -e "$2:Cargo.lock" 2>/dev/null || return 1
  git -C "$1" show "$2:Cargo.lock" | cksum | awk '{print $1 " " $2}'
}
# cache_volumes LISTING / run_volumes LISTING: the cache volumes, and the volumes of single runs (--fresh, or kept), in
# what `container volume list --quiet` printed.
cache_volumes() { printf '%s\n' "$1" | grep -x "${CACHE_PREFIX}[0-9][0-9]*"; }
run_volumes() { printf '%s\n' "$1" | grep -x 'procession-ci-[0-9]\{8\}-[0-9]\{6\}-[0-9][0-9]*'; }

# -- the lock: one container at a time mounts the cache ---------------------------------------------------------------------
# A directory (mkdir is atomic) with a file `owner`: pid=, container=, keep=, started=. It is held while the run with that
# pid lives, or while its container exists (a kept one, or one whose run was killed). Needs CONTAINER (the tool).
owner_field() { printf '%s\n' "$2" | tr ' ' '\n' | sed -n "s/^$1=//p" | head -n 1; }
# alive_run PID: a process with that pid runs, and it is a run.sh.
alive_run() {
  kill -0 "$1" 2>/dev/null || return 1
  cmd=$(ps -p "$1" -o command= 2>/dev/null) || return 0
  case "$cmd" in *run.sh*) return 0 ;; *) return 1 ;; esac
}
# lock_holder DIR: prints who holds the lock and returns 0; returns 1 if it is free or stale.
lock_holder() {
  [ -d "$1" ] || return 1
  owner=$(cat "$1/owner" 2>/dev/null)
  if [ -z "$owner" ]; then
    echo "$1 has no owner yet (a run is taking it now, or one left it: if no run is going on, rm -rf $1)"
    return 0
  fi
  pid=$(owner_field pid "$owner")
  if [ -n "$pid" ] && alive_run "$pid"; then echo "the run with pid $pid uses it ($owner)"; return 0; fi
  holder=$(owner_field container "$owner")
  [ -n "$holder" ] || return 1
  listed=$("$CONTAINER" list --all --quiet 2>&1) || {
    echo "cannot tell whether the container $holder still has it (container list --all --quiet failed: $(printf '%s\n' "$listed" | head -n 1))"
    return 0
  }
  if printf '%s\n' "$listed" | grep -qxF "$holder"; then
    echo "the container $holder has it mounted ($owner); when done with it:  container delete --force $holder"
    return 0
  fi
  return 1
}
# lock_take DIR OWNER: takes the lock, a stale one too. Prints why not and returns 1 if it is held.
lock_take() {
  mkdir -p "${1%/*}" 2>/dev/null
  if ! mkdir "$1" 2>/dev/null; then
    if why=$(lock_holder "$1"); then printf '%s\n' "$why"; return 1; fi
    echo "note: taking over the lock of a run that ended without releasing it: $(cat "$1/owner" 2>/dev/null)"
    rm -rf "$1"
    mkdir "$1" 2>/dev/null || { echo "another run took the lock just now"; return 1; }
  fi
  printf '%s\n' "$2" > "$1/owner"
}
# lock_release DIR: removes the lock if this shell holds it.
lock_release() {
  [ -f "$1/owner" ] || return 0
  [ "$(owner_field pid "$(cat "$1/owner")")" = "$$" ] && rm -rf "$1"
  return 0
}

# -- free space on the Mac ----------------------------------------------------------------------------------------------------
# free_gib DIR: the whole GiB free on DIR's file system (DF is df, or the tests' stand-in).
free_gib() {
  kib=$("${DF:-df}" -P -k "$1" 2>/dev/null | awk 'NR==2 { print $4 }')
  case "$kib" in ''|*[!0-9]*) return 1 ;; esac
  echo $((kib / 1048576))
}
# Refuse below, warn below (GiB): a run that builds from nothing (cold, --fresh), one with a warm cache, and during a run.
# shellcheck disable=SC2034
SPACE_COLD_REFUSE=45 SPACE_COLD_WARN=75
# shellcheck disable=SC2034
SPACE_WARM_REFUSE=25 SPACE_WARM_WARN=55
# shellcheck disable=SC2034
SPACE_DURING=10
