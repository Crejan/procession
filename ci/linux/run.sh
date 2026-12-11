#!/bin/sh
# The Linux test run of the workspace, on the Mac, in a fresh container of Apple's `container` tool.
#   sh ci/linux/run.sh [OPTIONS] [CHECKOUT]
# CHECKOUT is a checkout of the repository (default: the one this script lies in). What is tested is its commit (HEAD).
#
# Written where the tool cannot run; the commands were taken from the tool's documentation for release 1.1.0 (README.md says
# which flags were read there and which are inferred). The owner has run it since 2026-11-20. NOT RUN YET with the real tool:
# the build cache, the step limits, --full, --drop-cache and what an interrupt does. What was run: `sh -n`, the helpers in
# lib.sh, the scripts of inside/ that need no Linux, and this script's flow against a stand-in for the tool (tests/run-tests.sh).
#
# The steps, in order (each with its own log and its own PASS or FAIL). Those marked * are only in a run with --full:
#   image          container build: Debian 13, the Rust toolchain, the tools (Containerfile)
#   start          the work volume (the build cache, or a new one with --fresh) and a fresh container
#   copy-in        the commit as a git bundle, the scripts of inside/ and the cache's key, as one tar file
#   unpack         unpacked inside
#   prepare        root: checks the image, makes the build cache ready, brings the checkout to the commit as the user
#                  `builder` (a kept checkout moved by git, or a clone), writes down kernel and architecture
#   fetch          builder: cargo fetch --locked (the only step that uses the network inside)
#   test-umask-022, test-umask-002*, test-umask-077*
#                  builder: cargo test --workspace --offline --no-fail-fast, with every strict switch set
#   clippy         builder: cargo clippy --workspace --all-targets --offline -- -D warnings
#   clippy-sets*   builder: crates/p-act/proposals/clippy-sets.sh (clippy per feature set of ci/clippy-sets.txt, the sweep's list too)
#   pact-guard     builder: cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order
#   probe-test-verbs*
#                  builder: cargo test -p p-robe --offline --features test-verbs --no-fail-fast (the test targets that need the feature)
#   player-service builder: cargo test -p p-layer --offline --features service-tests --no-fail-fast (player service, its tests)
#   reserve-engine*
#                  builder: cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests
#                  --no-fail-fast (the repository engine's tests, restic among them)
#   admin-check    root: crates/p-age/proposals/admin-group-check/check-administrators.sh
#   admin-undo     root: its undo, and a look for leftovers
#   syslog         root: rsyslogd started and proved (probe's audit line needs a syslog; there is no journald here)
#   stage-a1, stage-a2, stage-a3
#                  root: crates/p-robe/proposals/stage1/a1-prepare.sh, a2-check-rule.sh, a3-run-cross.sh
#   stage-a-undo   root: its undo.sh, and a look for leftovers
#   usher-linux-rt root: cargo test -p p-usher --offline --test linux_rt (SCHED_FIFO, CAP_SYS_NICE); a test that skipped itself is SKIP
#   admin-root     root: cargo test -p p-age --offline --test administrators (the branch for uid 0); FAIL if not uid 0 or if no test ran
#   package*       also with --package: builder: ci/package/package.sh in a new, empty target, never the cache (release
#                  binaries as an archive with digests, into the result)
#   collect        root: what the container holds for the result, packed
#   copy-out       the packed file copied to the Mac
#   cleanup        the container deleted, and a --fresh run's volume (not with --keep)
# A step that depends on one that did not pass is NOT-RUN, which counts as not passed. A step whose command passed but whose
# tests did not run is SKIP, which counts as not passed either (RESULT: INCOMPLETE). A step left out (no --full) is named as
# not part of the run and counts for nothing. A step past its limit is FAIL with the cause timeout: it is stopped inside the
# container, and the run goes on with the next step. Below 10 GiB free on the Mac, the remaining steps are NOT-RUN.
#
# The build cache (the default): /work is the volume procession-ci-cache-<CRC>, kept between runs, with CARGO_HOME, the build
# output and the checkout. Its key is the layout, the image's name and digest, and the commit's Cargo.lock: another key gets a
# new, empty cache, and the old one is deleted. One container at a time mounts it (a lock in ~/Library/Caches/procession-linux-ci;
# a kept container holds it). /tmp and all else outside /work are new each run. --fresh: no cache, a new volume deleted at the
# end. Before a release: sh ci/linux/run.sh --fresh --full.
#
# Exit code: 0 only if every step of the run passed; 1 if a step failed, was not run or was skipped; 2 if it could not start (a
# STOP line says why). It writes into the result directory, the lock's directory and the tool's own store (the image, the build
# cache, and the container and the --fresh volume it deletes again). The checkout is only read.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib.sh"

# -- arguments ----------------------------------------------------------------------------------------------------------
CONTAINER=${CONTAINER_BIN:-container}   # the tool; the tests put a stand-in here
DF=${CI_LINUX_DF:-df}                   # and here
LOCK_DIR=${CI_LINUX_STATE:-$HOME/Library/Caches/procession-linux-ci}/cache.lock
BACKSTOP=${CI_LINUX_BACKSTOP:-300}      # seconds past a step's limit after which run.sh stops waiting for container exec
STORE="$HOME/Library/Application Support/com.apple.container"
[ -d "$STORE" ] || STORE=$HOME
RUST=1.97.0
CACHE_SIZE=40g
OUT=
CPUS=
CPUS_NOTE=
MEMORY=8g
WORK_SIZE=
HEAD_ONLY=0
KEEP=0
PACKAGE=0
FULL=0
FRESH=0
DROP=0
TIMEOUTS=
ONLY=
KEPT=
CHECKOUT=

usage() {
  cat <<USAGE
usage: sh ci/linux/run.sh [OPTIONS] [CHECKOUT]
  CHECKOUT          a checkout of the repository; default: the one this script lies in. Its commit (HEAD) is tested.
  --full            also the steps $FULL_ONLY.
                    Required before a release, with --fresh.
  --fresh           no build cache: a new work volume, deleted at the end, and everything built from nothing.
                    Required before a release:  sh ci/linux/run.sh --fresh --full
  --drop-cache      delete the build cache (every volume procession-ci-cache-*), then stop. Refused while a run or a kept
                    container uses it.
  --package         also the step package (a run with --full has it already): ci/package/package.sh as the builder, in a
                    new, empty target, never the cache; release binaries of the commit for the container's architecture as
                    an archive with digests. It comes back in results.tar under out/package/.
  --timeout STEP=SECONDS
                    the limit of one step (repeatable). A step past it is stopped inside the container and is FAIL with the
                    cause timeout; the run goes on. The defaults, in seconds:
$(for s in image start copy-in unpack $INSIDE_STEPS copy-out cleanup; do printf '%s=%s\n' "$s" "$(step_timeout "$s")"; done | paste -d ' ' - - - - - | sed 's/^/                      /')
  --out DIR         where the result goes: a directory that does not exist yet, or an empty one.
                    Default: a new directory under \$TMPDIR.
  --rust X.Y.Z      the Rust toolchain in the image (default $RUST; the workspace's lowest is 1.91.0)
  --cpus N          processors for the container (default 6, or this Mac's number if it has fewer)
  --memory SIZE     memory for the container, as the tool takes it, e.g. 8g (default $MEMORY; the tool's own default is 1g)
  --work-size SIZE  with --fresh: the size of its work volume (default 60g). The build cache is always $CACHE_SIZE.
  --head-only       test the commit although tracked files differ from it (the changes are NOT tested; the result says so).
                    Without this, a checkout with such changes is refused.
  --keep            keep the container afterwards (and a --fresh run's volume), for looking; the commands to enter and
                    delete are printed. A kept container holds the build cache: no run with the cache starts until it is
                    deleted.
  --only STEP --container NAME
                    run ONE step again in a container that an earlier run kept (--keep; NAME is the name that run printed).
                    The scripts of inside/ are copied in afresh first, so a script that was corrected is the one that runs;
                    the checkout inside stays the commit of the kept run. Nothing is built, started or deleted.
                    STEP is one of: $INSIDE_STEPS
  -h, --help        this text
The result: DIR/RESULT.txt (PASS, SKIP or FAIL per step, the commit, the image, the build cache, kernel and architecture, and
every log), with the logs also as files in DIR/logs/.
USAGE
}

ARGC=$#
while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) [ "$#" -ge 2 ] || stop "--out needs a directory"; OUT=$2; shift 2 ;;
    --rust) [ "$#" -ge 2 ] || stop "--rust needs a version"; RUST=$2; shift 2 ;;
    --cpus) [ "$#" -ge 2 ] || stop "--cpus needs a number"; CPUS=$2; shift 2 ;;
    --memory) [ "$#" -ge 2 ] || stop "--memory needs a size"; MEMORY=$2; shift 2 ;;
    --work-size) [ "$#" -ge 2 ] || stop "--work-size needs a size"; WORK_SIZE=$2; shift 2 ;;
    --head-only) HEAD_ONLY=1; shift ;;
    --keep) KEEP=1; shift ;;
    --package) PACKAGE=1; shift ;;
    --full) FULL=1; shift ;;
    --fresh) FRESH=1; shift ;;
    --drop-cache) DROP=1; shift ;;
    --timeout)
      [ "$#" -ge 2 ] || stop "--timeout needs STEP=SECONDS"
      valid_timeout "$2" || stop "--timeout wants STEP=SECONDS, a step and a whole number above zero, not: $2 (the steps: sh ci/linux/run.sh --help)"
      TIMEOUTS="$TIMEOUTS $2"; shift 2 ;;
    --only) [ "$#" -ge 2 ] || stop "--only needs the name of a step"; ONLY=$2; shift 2 ;;
    --container) [ "$#" -ge 2 ] || stop "--container needs the name of a kept container"; KEPT=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "unknown option: $1 (sh ci/linux/run.sh --help)" ;;
    *) [ -z "$CHECKOUT" ] || stop "one checkout only: $CHECKOUT and $1"; CHECKOUT=$1; shift ;;
  esac
done

# -- preconditions (nothing changed yet) ----------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this runs on the Mac (Apple's container tool); this is $(uname -s)"
for tool in git tar cksum awk sed grep tail tr wc mktemp date cp sysctl ps sleep paste; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed"
done
command -v "$DF" >/dev/null 2>&1 || stop "df is not installed: $DF"
command -v "$CONTAINER" >/dev/null 2>&1 || stop "the container tool is not on the PATH: $CONTAINER"

# system_up: the tool's services answer, or STOP.
system_up() {
  STATUS=$(run_limited 120 "$CONTAINER" system status 2>&1); RC=$?
  [ "$RC" = 0 ] && return 0
  echo "STOP: the container services do not answer ($CONTAINER system status). Start them with:  container system start" >&2
  echo "    exit code: $RC" >&2
  if [ -n "$STATUS" ]; then printf '%s\n' "$STATUS" | sed 's/^/    | /' >&2; else echo "    | (it printed nothing)" >&2; fi
  exit 2
}

# --drop-cache: on its own, before anything of a run.
if [ "$DROP" = 1 ]; then
  [ "$ARGC" = 1 ] || stop "--drop-cache goes alone: it deletes the build cache and runs nothing"
  system_up
  if why=$(lock_holder "$LOCK_DIR"); then stop "the build cache is in use, so it is not deleted: $why"; fi
  LISTING=$(run_limited 120 "$CONTAINER" volume list --quiet 2>&1) || stop "container volume list --quiet failed: $LISTING"
  LEFT=0
  FOUND=$(cache_volumes "$LISTING")
  for v in $FOUND; do
    if run_limited 300 "$CONTAINER" volume delete "$v"; then echo "deleted the build cache $v"
    else echo "COULD NOT delete the build cache $v; by hand:  container volume delete $v"; LEFT=1; fi
  done
  [ -n "$FOUND" ] || echo "there is no build cache (no volume procession-ci-cache-*)"
  rm -rf "$LOCK_DIR"
  for v in $(run_volumes "$LISTING"); do echo "note: the volume of an earlier --fresh or --keep run is still there:  container volume delete $v"; done
  exit "$LEFT"
fi

valid_rust_version "$RUST" || stop "--rust wants a version of three numbers such as 1.97.0, not: $RUST"
if [ -z "$CPUS" ]; then
  CPUS=6
  if NCPU=$(sysctl -n hw.ncpu 2>/dev/null) && valid_count "$NCPU"; then
    [ "$NCPU" -lt "$CPUS" ] && CPUS=$NCPU
  else
    CPUS_NOTE="the number of this Mac's processors could not be read (sysctl -n hw.ncpu): 6 was not checked against it"
  fi
fi
valid_count "$CPUS" || stop "--cpus wants a whole number above zero, not: $CPUS"
valid_size "$MEMORY" || stop "--memory wants a size such as 8g, not: $MEMORY"
if [ -n "$WORK_SIZE" ] && [ "$FRESH" != 1 ]; then
  stop "--work-size is the size of a --fresh run's volume; the build cache is always $CACHE_SIZE"
fi
WORK_SIZE=${WORK_SIZE:-60g}
valid_size "$WORK_SIZE" || stop "--work-size wants a size such as 60g, not: $WORK_SIZE"
if [ -n "$ONLY" ] || [ -n "$KEPT" ]; then
  { [ -n "$ONLY" ] && [ -n "$KEPT" ]; } || stop "--only STEP and --container NAME go together: one step, in the container an earlier run kept with --keep"
  step_script "$ONLY" >/dev/null || stop "--only: $ONLY is not a step inside the container; the steps are: $INSIDE_STEPS"
  case "$KEPT" in *[!A-Za-z0-9._-]*) stop "--container: not a container's name: $KEPT" ;; esac
  [ "$KEEP" = 0 ] || stop "--keep has no meaning with --only: a kept container is never deleted by it"
  [ "$FRESH$FULL$PACKAGE" = 000 ] || stop "--fresh, --full and --package have no meaning with --only: it runs one step in a kept container"
fi
for f in Containerfile lib.sh inside/step.sh inside/common.sh inside/prepare.sh inside/cache.sh inside/facts.sh \
  inside/clone-bundle.sh inside/move-checkout.sh inside/user-step.sh inside/root-step.sh; do
  [ -f "$HERE/$f" ] || stop "$HERE/$f is missing"
done

# The checkout: the top of a git work tree, its commit readable, and the files the steps run present IN THE COMMIT (the
# commit is what goes in, not the files on disk).
if [ -z "$CHECKOUT" ]; then
  CHECKOUT=$(git -C "$HERE" rev-parse --show-toplevel 2>/dev/null) || stop "this script does not lie in a checkout; name the CHECKOUT"
fi
[ -d "$CHECKOUT" ] || stop "$CHECKOUT is not a directory"
checkout_state "$CHECKOUT" || stop "$CHECKOUT is not a git checkout with a commit"
[ "$(cd "$CHECKOUT" && pwd -P)" = "$(cd "$TOP" && pwd -P)" ] || stop "$CHECKOUT is inside a checkout but is not its top ($TOP): name the top"
for f in Cargo.lock Cargo.toml \
  crates/p-age/proposals/admin-group-check/check-administrators.sh crates/p-age/proposals/admin-group-check/undo-administrators.sh \
  crates/p-age/proposals/admin-group-check/common.sh \
  crates/p-robe/proposals/stage1/a1-prepare.sh crates/p-robe/proposals/stage1/a2-check-rule.sh \
  crates/p-robe/proposals/stage1/a3-run-cross.sh crates/p-robe/proposals/stage1/undo.sh crates/p-robe/proposals/stage1/b-common.sh \
  crates/p-act/proposals/clippy-sets.sh ci/clippy-sets.txt; do
  git -C "$CHECKOUT" cat-file -e "HEAD:$f" 2>/dev/null || stop "the commit $COMMIT of $CHECKOUT has no $f: this is not the workspace, or an older commit than the steps need"
done
if [ -z "$ONLY" ] && part_of_run package "$FULL" "$PACKAGE"; then
  git -C "$CHECKOUT" cat-file -e "HEAD:ci/package/package.sh" 2>/dev/null || stop "the commit $COMMIT of $CHECKOUT has no ci/package/package.sh: the step package needs it"
fi
# (With --only nothing of the checkout goes in, so its changes are not a reason to refuse.)
if [ "$DIRTY" != 0 ] && [ "$HEAD_ONLY" != 1 ] && [ -z "$ONLY" ]; then
  stop "$DIRTY tracked file(s) in $CHECKOUT differ from the commit, and only the commit is tested: commit them, or give --head-only to test the commit without them (git -C $CHECKOUT status --short)"
fi
if [ -n "$OUT" ]; then
  if [ -e "$OUT" ] || [ -L "$OUT" ]; then
    { [ -d "$OUT" ] && [ ! -L "$OUT" ] && [ -z "$(ls -A "$OUT")" ]; } || stop "--out $OUT exists and is not an empty directory: a result is never written over another"
  fi
fi
system_up

# -- what this run is -------------------------------------------------------------------------------------------------------
NAME="procession-ci-$(date +%Y%m%d-%H%M%S)-$$"
[ -z "$ONLY" ] || NAME=$KEPT
STARTED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
CACHE_NAME=
CACHE_COLD=1
CACHE_WHY=
VOLUMES=
DROPPED=
if [ -n "$ONLY" ]; then CACHE_MODE=fresh          # prepare refuses to run twice in one container, as before the cache
elif [ "$FRESH" = 1 ]; then CACHE_MODE=fresh CACHE_WHY=--fresh
else CACHE_MODE=cached; fi
OMITTED=
if [ -z "$ONLY" ]; then
  for s in $FULL_ONLY; do part_of_run "$s" "$FULL" "$PACKAGE" || OMITTED="$OMITTED $s"; done
fi
OMITTED=${OMITTED# }
STAGE=
CHILD=
WATCH=
HOST_LIMIT=300
TIMED_OUT=0
CONTAINER_MADE=0
VOLUME_MADE=0
CLEANED=0
LOCK_HELD=0
NUMBER=0
EXPECTED=
GATE=
LOW=
DEAD=
VOL=

# tool ARGUMENT...: the container tool, within HOST_LIMIT seconds.
tool() {
  run_limited "$HOST_LIMIT" "$CONTAINER" "$@"
  tool_rc=$?
  if [ "$tool_rc" = 124 ]; then TIMED_OUT=1; echo "timeout: container $1 ran past $HOST_LIMIT s and was stopped"; fi
  return "$tool_rc"
}
# delete_all: the container, then a volume this run made (never the cache). Prints what it did; returns 1 if either stays.
delete_all() {
  left=0
  if [ "$CONTAINER_MADE" = 1 ]; then
    if tool delete --force "$NAME"; then echo "deleted the container $NAME"; CONTAINER_MADE=0
    else echo "COULD NOT delete the container $NAME; by hand:  container delete --force $NAME"; left=1; fi
  fi
  if [ "$VOLUME_MADE" = 1 ]; then
    if tool volume delete "$NAME"; then echo "deleted the volume $NAME"; VOLUME_MADE=0
    else echo "COULD NOT delete the volume $NAME; by hand:  container volume delete $NAME"; left=1; fi
  fi
  [ "$CACHE_MODE" = cached ] && [ -n "$CACHE_NAME" ] && echo "the build cache $CACHE_NAME stays for the next run"
  return "$left"
}
# On an interrupt (INT, TERM, HUP) or an early end: what runs is stopped, the container and a --fresh volume are deleted, and
# the lock is released. With --keep the container stays, with what its step started stopped, and keeps the lock.
on_exit() {
  rc=$?
  trap - EXIT INT TERM HUP
  # Back to the screen: an interrupt comes while a step's output goes to its log.
  exec 1>&3 2>&4
  for p in $CHILD $WATCH; do kill -TERM "$p" 2>/dev/null; done
  if [ -n "$CHILD" ]; then sleep 1; kill -KILL "$CHILD" 2>/dev/null; fi
  CHILD='' WATCH='' HOST_LIMIT=300
  if [ "$CLEANED" != 1 ]; then
    if [ "$KEEP" = 1 ] && [ "$CONTAINER_MADE" = 1 ]; then
      echo "the run ended early; the container $NAME is kept (--keep). What its step started is stopped:"
      run_limited 120 "$CONTAINER" exec "$NAME" sh /ci/inside/step.sh --stop
      echo "  delete it:  container delete --force $NAME"
    else
      if [ "$CONTAINER_MADE$VOLUME_MADE" != 00 ]; then echo "the run ended early: deleting what it made"; delete_all; fi
      [ -z "$STAGE" ] || rm -rf "$STAGE"
    fi
  fi
  { [ "$KEEP" = 1 ] && [ "$CONTAINER_MADE" = 1 ]; } || { [ "$LOCK_HELD" = 1 ] && lock_release "$LOCK_DIR"; }
  exit "$rc"
}
exec 3>&1 4>&2
trap on_exit EXIT
trap 'signalled 130' INT
trap 'signalled 143' TERM
trap 'signalled 129' HUP

# The lock comes first: a run that would wait for another one stops before it makes anything.
if [ "$CACHE_MODE" = cached ]; then
  if MSG=$(lock_take "$LOCK_DIR" "pid=$$ container=$NAME keep=$KEEP started=$STARTED"); then
    LOCK_HELD=1
    [ -z "$MSG" ] || printf '%s\n' "$MSG"
  else
    echo "STOP: the build cache is in use: $MSG" >&2
    echo "    wait for it, or run without the cache:  sh $HERE/run.sh --fresh" >&2
    exit 2
  fi
fi

# -- the result directory (everything this run writes on the Mac is under it, but the lock) -----------------------------------
if [ -z "$OUT" ]; then
  OUT=$(mktemp -d "${TMPDIR:-/tmp}/procession-linux-ci.XXXXXX") || stop "cannot make a result directory under ${TMPDIR:-/tmp}"
else
  [ -d "$OUT" ] || mkdir -p "$OUT" || stop "cannot make $OUT"
fi
OUT=$(cd "$OUT" && pwd -P)
chmod 0755 "$OUT"
LOGS=$OUT/logs
STAGE=$OUT/stage
TABLE=$OUT/steps.tsv
SKIPPED=$OUT/skipped.txt
RESULT=$OUT/RESULT.txt
COMMANDS=$OUT/commands.txt
mkdir -m 0755 "$LOGS" "$STAGE" || stop "cannot make $LOGS and $STAGE"
: > "$TABLE"; : > "$SKIPPED"; : > "$COMMANDS"
chmod 0644 "$TABLE" "$SKIPPED" "$COMMANDS"
IMAGE=$(image_tag "$RUST" "$HERE/Containerfile") || stop "cannot make the image's name from $HERE/Containerfile"
load() { l=$(sysctl -n vm.loadavg 2>/dev/null | tr -d '{}' | sed 's/^ *//; s/ *$//'); echo "${l:-unknown}"; }
LOAD_START=$(load)
FREE_START=$(free_gib "$STORE") || FREE_START=unknown
FREE_END=unknown
LOAD_END=unknown

echo "result directory: $OUT"
if [ -n "$ONLY" ]; then
  echo "one step, $ONLY, in the kept container $NAME (its checkout is the commit of the run that kept it, whatever $CHECKOUT is at now)"
else
  echo "checkout: $CHECKOUT at $COMMIT"
  [ "$DIRTY" = 0 ] || echo "NOTE: $DIRTY tracked file(s) differ from the commit and are NOT tested (--head-only)"
  [ "$UNTRACKED" = 0 ] || echo "NOTE: $UNTRACKED untracked file(s) are not part of the commit and are NOT tested"
  echo "image: $IMAGE   container: $NAME   processors: $CPUS"
  [ -z "$CPUS_NOTE" ] || echo "NOTE: $CPUS_NOTE"
  if [ -n "$OMITTED" ]; then echo "run: the default; not part of it (--full adds them): $OMITTED"; else echo "run: full"; fi
fi

# -- running and recording steps ----------------------------------------------------------------------------------------
# GATE: empty while everything the next step depends on passed; else the name of the step that did not. LOW: why no step
# runs any more (the Mac's disk). DEAD: why the container is not used any more.
# begin NAME: the step's number and log file.
begin() {
  NUMBER=$((NUMBER + 1))
  STEP=$1
  EXPECTED="$EXPECTED $1"
  LOG=$LOGS/$(printf '%02d' "$NUMBER")-$1.log
  : > "$LOG"; chmod 0644 "$LOG"
  T0=$(date +%s)
}
# finish STATUS REASON: records the step, says it on the screen, and prints the whole log of a step that failed.
finish() {
  took=$(( $(date +%s) - T0 ))
  record_step "$TABLE" "$STEP" "$1" "$2" "$LOG"
  case "$1" in
    PASS) echo "PASS     $STEP   (about $took s)" ;;
    SKIP) echo "SKIP     $STEP   ($2; about $took s)" ;;
    NOT-RUN) echo "NOT-RUN  $STEP   ($2)" ;;
    *) echo "FAIL     $STEP   ($2; about $took s); its whole output:"; show_file "$2" "$LOG" ;;
  esac
}
# not_run NAME WHY: a step that depends on one that did not pass.
not_run() { begin "$1"; echo "not run: $2" > "$LOG"; finish NOT-RUN "$2"; }
# host_step NAME FUNCTION...: a step that is a function on the Mac; its exit code is the function's own.
host_step() {
  begin "$1"; shift
  HOST_LIMIT=$(limit_of "$STEP"); TIMED_OUT=0
  "$@" > "$LOG" 2>&1
  rc=$?
  HOST_LIMIT=300
  if [ "$rc" = 0 ]; then finish PASS "exit code 0"; return 0; fi
  if [ "$TIMED_OUT" = 1 ]; then finish FAIL "timeout: past its limit of $(limit_of "$STEP") s (--timeout $STEP=SECONDS)"; return 1; fi
  finish FAIL "exit code $rc"; return 1
}
# inside_step NAME COMMAND...: a step inside the container. The result is the result line the step itself wrote as its last
# line (inside/step.sh); the exit code of `container exec` is written down beside it and decides nothing. If container exec
# has not returned BACKSTOP seconds after the step's limit, run.sh stops waiting and stops the step inside itself.
inside_step() {
  begin "$1"; shift
  lim=$(limit_of "$STEP")
  run_limited $((lim + BACKSTOP)) "$CONTAINER" exec "$NAME" "$@" > "$LOG" 2>&1
  exec_rc=$?
  # For the result: how the driver started the step, and the exact command the step says it ran inside.
  {
    echo "$STEP"
    if [ "$STEP" = unpack ]; then echo "    from the Mac:  container exec $NAME sh -c '...'   (in run.sh: list /ci, unpack /ci/in.tar there)"
    else echo "    from the Mac:  container exec $NAME $*"; fi
    commands_of "$LOG" | sed 's/^/    inside, as root:  /'
  } >> "$COMMANDS"
  if rc=$(result_rc "$LOG" "$STEP"); then
    if [ -n "$(timeout_line "$LOG")" ]; then
      finish FAIL "timeout: past its limit of $lim s, stopped inside the container (--timeout $STEP=SECONDS)"; return 1
    fi
    if [ "$rc" = 0 ]; then
      why=$(skip_reason "$LOG")
      if [ -n "$why" ]; then finish SKIP "$why"; else finish PASS "exit code 0"; fi
      return 0
    fi
    finish FAIL "exit code $rc"; return 1
  fi
  if [ "$exec_rc" = 124 ]; then
    { echo; echo "timeout: container exec had not returned $BACKSTOP s after the step's limit of $lim s; run.sh stopped it, and stops the step inside:"; } >> "$LOG"
    if run_limited 120 "$CONTAINER" exec "$NAME" sh /ci/inside/step.sh --stop >> "$LOG" 2>&1; then
      echo "the container answered: it serves the next step" >> "$LOG"
    else
      DEAD="the container did not answer after $STEP ran past its limit: it is not used again"
      echo "$DEAD" >> "$LOG"
    fi
    finish FAIL "timeout: past its limit of $lim s, and container exec did not return"
    return 1
  fi
  finish FAIL "no result line at the end of its output: the step did not finish (container exec exited $exec_rc)"
  return 1
}
# disk_ok: the Mac has SPACE_DURING GiB or more free. Once not, LOW says so and no later step runs (but collect and copy-out).
disk_ok() {
  [ -z "$LOW" ] || return 1
  free=$(free_gib "$STORE") || return 0
  [ "$free" -lt "$SPACE_DURING" ] || return 0
  LOW="the Mac has $free GiB free: a step now could fail from EIO, not from the commit"
  echo "NOTE: $LOW; the remaining steps are not run"
  return 1
}
# step NAME [final]: the step's script of inside/ (step_script in lib.sh says which), through step.sh, which writes the result
# line and keeps the step within its limit. A final step (collect) runs on a nearly full disk too.
step() {
  sname=$1
  if [ -n "$DEAD" ]; then not_run "$sname" "$DEAD"; return 1; fi
  if [ "${2:-}" != final ] && ! disk_ok; then not_run "$sname" "$LOW"; return 1; fi
  words=$(step_script "$sname") || stop "run.sh names a step that lib.sh does not know: $sname"
  # shellcheck disable=SC2086
  set -- $words
  script=$1; shift
  inside_step "$sname" sh /ci/inside/step.sh --timeout "$(limit_of "$sname")" "$sname" sh "/ci/inside/$script" "$@"
}
# gated NAME: run the step unless something it depends on did not pass.
gated() {
  if [ -n "$GATE" ]; then not_run "$1" "$GATE did not pass"; return 1; fi
  step "$1"
}
want() { part_of_run "$1" "$FULL" "$PACKAGE"; }
# note_skipped: the SKIPPED lines of the step that just ran, for the result (tests that have no strict switch).
note_skipped() {
  found=$(skipped_lines "$LOG") || return 0
  [ -n "$found" ] || return 0
  { echo "in $STEP ($LOG):"; printf '%s\n' "$found" | sed 's/^/    /'; } >> "$SKIPPED"
}
# tested NAME: a step whose tests may say SKIPPED, if it is part of this run.
tested() {
  want "$1" || return 0
  gated "$1"; t_rc=$?
  note_skipped
  return "$t_rc"
}

# -- the steps on the Mac: image, cache, container, the commit copied in ---------------------------------------------------
build_image() {
  echo "$CONTAINER build --progress plain --tag $IMAGE --file $HERE/Containerfile --build-arg RUST_VERSION=$RUST $HERE"
  tool build --progress plain --tag "$IMAGE" --file "$HERE/Containerfile" --build-arg "RUST_VERSION=$RUST" "$HERE"
}
# use_fresh WHY: this run goes without the cache, as --fresh would.
use_fresh() {
  CACHE_MODE=fresh CACHE_WHY=$1
  echo "NOTE: this run does not use the build cache: $1"
  lock_release "$LOCK_DIR"; LOCK_HELD=0
}
# setup_cache: the key and the cache's name; every other cache volume deleted (one is kept); cold or warm.
setup_cache() {
  digest=$(image_digest "$OUT/image-inspect.json") || { use_fresh "no image digest in what container image inspect printed (image-inspect.json)"; return 0; }
  sum=$(lock_sum "$CHECKOUT" "$COMMIT") || { use_fresh "cannot read the commit's Cargo.lock"; return 0; }
  cache_key "$IMAGE" "$digest" "$sum" > "$STAGE/cache-key" || { use_fresh "cannot write $STAGE/cache-key"; return 0; }
  CACHE_NAME=$(cache_name < "$STAGE/cache-key") || { use_fresh "cannot make the cache's name"; return 0; }
  VOLUMES=$(tool volume list --quiet 2>&1) || { use_fresh "container volume list --quiet failed: $(printf '%s\n' "$VOLUMES" | head -n 1)"; VOLUMES=; return 0; }
  for v in $(cache_volumes "$VOLUMES"); do
    [ "$v" = "$CACHE_NAME" ] && continue
    echo "deleting the build cache $v: it was made for another key (image, image digest or Cargo.lock); one cache is kept"
    if tool volume delete "$v"; then DROPPED="$DROPPED $v"; else echo "note: it could not be deleted; by hand:  container volume delete $v"; fi
  done
  for v in $(run_volumes "$VOLUMES"); do
    echo "note: the volume of an earlier --fresh or --keep run is still there; when nothing uses it:  container volume delete $v"
  done
  if cache_volumes "$VOLUMES" | grep -qxF "$CACHE_NAME"; then CACHE_COLD=0; else CACHE_COLD=1; fi
  echo "build cache: $CACHE_NAME ($([ "$CACHE_COLD" = 1 ] && echo "new: everything is built" || echo "there: it is reused"))"
}
# leftovers: what could be deleted to make room.
leftovers() {
  for v in $(run_volumes "$VOLUMES"); do echo "    the volume of an earlier --fresh or --keep run:  container volume delete $v"; done
  if [ -n "$CACHE_NAME" ] && cache_volumes "$VOLUMES" | grep -qxF "$CACHE_NAME"; then
    echo "    the build cache $CACHE_NAME (at most $CACHE_SIZE):  sh $HERE/run.sh --drop-cache"
  fi
  return 0
}
# check_space: refuse to start, or warn, by what the Mac has free and what this run will build.
check_space() {
  FREE_START=$(free_gib "$STORE") || { FREE_START=unknown; echo "NOTE: the free space of $STORE cannot be read (df): not checked"; return 0; }
  if [ "$CACHE_MODE" = cached ] && [ "$CACHE_COLD" = 0 ]; then kind=warm refuse=$SPACE_WARM_REFUSE warn=$SPACE_WARM_WARN
  else kind=cold refuse=$SPACE_COLD_REFUSE warn=$SPACE_COLD_WARN; fi
  if [ "$FREE_START" -lt "$refuse" ]; then
    {
      echo "STOP: the Mac has $FREE_START GiB free ($STORE); a $kind run starts only with $refuse GiB or more. Make room first:"
      leftovers
    } >&2
    CLEANED=1
    rm -rf "$STAGE"
    lock_release "$LOCK_DIR"; LOCK_HELD=0
    exit 2
  fi
  if [ "$FREE_START" -lt "$warn" ]; then
    echo "WARN: the Mac has $FREE_START GiB free; below $warn GiB a $kind run can fill the disk if other builds run beside it"
    leftovers
  fi
  return 0
}
start_container() {
  if [ "$CACHE_MODE" = cached ]; then
    VOL=$CACHE_NAME
    if [ "$CACHE_COLD" = 1 ]; then
      echo "$CONTAINER volume create -s $CACHE_SIZE --label procession-ci-key=${CACHE_NAME#"$CACHE_PREFIX"} $CACHE_NAME"
      tool volume create -s "$CACHE_SIZE" --label "procession-ci-key=${CACHE_NAME#"$CACHE_PREFIX"}" "$CACHE_NAME" || { echo "the build cache was not made"; return 1; }
    else
      echo "the build cache $CACHE_NAME is there: it is used"
    fi
  else
    VOL=$NAME
    echo "$CONTAINER volume create -s $WORK_SIZE $NAME"
    VOLUME_MADE=1
    tool volume create -s "$WORK_SIZE" "$NAME" || { echo "the volume was not made"; VOLUME_MADE=0; return 1; }
  fi
  # --init: a small first process that reaps orphans (the undo scripts wait for processes to be gone). sleep keeps it alive.
  echo "$CONTAINER run --detach --init --name $NAME --cpus $CPUS --memory $MEMORY --volume $VOL:/work $IMAGE sleep infinity"
  CONTAINER_MADE=1
  tool run --detach --init --name "$NAME" --cpus "$CPUS" --memory "$MEMORY" --volume "$VOL:/work" "$IMAGE" sleep infinity
}
copy_in() {
  cp -R "$HERE/inside" "$STAGE/inside" || return 1
  # ustar, and no Apple metadata files: what GNU tar inside unpacks without remarks.
  if [ -n "$ONLY" ]; then
    # One step in a kept container: the scripts only. The commit inside stays the one the kept run cloned.
    COPYFILE_DISABLE=1 tar --format ustar -cf "$STAGE/in.tar" -C "$STAGE" inside || return 1
  else
    stage_bundle "$CHECKOUT" "$STAGE/head.bundle" || { echo "git bundle create failed for $CHECKOUT"; return 1; }
    files="head.bundle inside"
    [ "$CACHE_MODE" = cached ] && files="$files cache-key"
    # shellcheck disable=SC2086
    COPYFILE_DISABLE=1 tar --format ustar -cf "$STAGE/in.tar" -C "$STAGE" $files || return 1
  fi
  ls -l "$STAGE/in.tar"
  echo "$CONTAINER cp $STAGE/in.tar $NAME:/ci/"
  tool cp "$STAGE/in.tar" "$NAME:/ci/"
}
copy_out() {
  echo "$CONTAINER cp $NAME:/ci/results.tar $OUT/"
  tool cp "$NAME:/ci/results.tar" "$OUT/" || return 1
  [ -s "$OUT/results.tar" ] || { echo "the copy reported success, and $OUT/results.tar is not there or is empty"; ls -la "$OUT"; return 1; }
  ls -l "$OUT/results.tar"
  want package && echo "the archive of the package step:  tar -xf $OUT/results.tar -C $OUT out/package"
  return 0
}

# unpack: as root; --no-same-owner: the files are root's, not the Mac user's number. The listing is there for the case that the
# copy put the file somewhere else than the documentation's example says.
unpack() {
  inside_step unpack sh -c 'ls -la /ci; tar --no-same-owner -xf /ci/in.tar -C /ci; rc=$?; echo; echo "CI-LINUX-RESULT step=unpack rc=$rc"'
}

# -- one step in a kept container (--only) ------------------------------------------------------------------------------
# The scripts go in afresh, then the one step runs. Nothing is built, started or deleted; the container stays as kept.
only_run() {
  CLEANED=1
  host_step copy-in copy_in || GATE=copy-in
  if [ -z "$GATE" ]; then unpack || GATE=unpack; else not_run unpack "$GATE did not pass"; fi
  gated "$ONLY"
  [ -z "$GATE" ] && note_skipped
  rm -rf "$STAGE"
  if tool volume list --quiet 2>/dev/null | grep -qxF "$NAME"; then
    echo "the container $NAME is as kept; delete it with:  container delete --force $NAME && container volume delete $NAME"
  else
    echo "the container $NAME is as kept; delete it with:  container delete --force $NAME"
  fi
}

# -- the run ----------------------------------------------------------------------------------------------------------------
# stage_a NAME: Stage A, each script only after the one before it ended well (the runbook's order).
stage_a() {
  if [ -n "$STAGE_GATE" ] && [ -z "$LOW$DEAD" ]; then not_run "$1" "$STAGE_GATE did not pass"; return 1; fi
  step "$1" || { STAGE_GATE=$1; return 1; }
}
full_run() {
host_step image build_image || GATE=image
if [ -z "$GATE" ]; then
  # What the tool says the image is, kept whole; the cache's key takes its digest from it.
  tool image inspect "$IMAGE" > "$OUT/image-inspect.json" 2>&1 || echo "note: container image inspect failed; see $OUT/image-inspect.json"
  [ "$CACHE_MODE" = cached ] && setup_cache
  check_space
fi
if [ -z "$GATE" ]; then host_step start start_container || GATE=start; else not_run start "$GATE did not pass"; fi
if [ -z "$GATE" ]; then host_step copy-in copy_in || GATE=copy-in; else not_run copy-in "$GATE did not pass"; fi
if [ -z "$GATE" ]; then unpack || GATE=unpack; else not_run unpack "$GATE did not pass"; fi

# -- the steps inside ---------------------------------------------------------------------------------------------------
gated prepare || GATE=${GATE:-prepare}
gated fetch || GATE=${GATE:-fetch}
# From here a failure stops only what depends on it: the test runs, clippy and the guard are each run whatever the others say.
for mask in 022 002 077; do tested "test-umask-$mask"; done
gated clippy
want clippy-sets && gated clippy-sets
gated pact-guard
tested probe-test-verbs
tested player-service
tested reserve-engine

# The administrators' group check; its undo runs whenever the check was started, passed or not.
gated admin-check
gated admin-undo

# Stage A: the undo whenever a1 was started.
STAGE_GATE=$GATE
stage_a syslog
stage_a stage-a1
A1_STARTED=0
[ "$(status_of "$TABLE" stage-a1)" = NOT-RUN ] || A1_STARTED=1
stage_a stage-a2
stage_a stage-a3
if [ "$A1_STARTED" = 1 ]; then step stage-a-undo; else not_run stage-a-undo "stage-a1 was not started"; fi

# As root, and after every step that builds as the builder: it shares CARGO_HOME with them.
tested usher-linux-rt
gated admin-root

# The release archive of the commit (--full, --package), after everything that tests; it lands in what collect packs.
want package && gated package

# -- what the container holds, and the end --------------------------------------------------------------------------------
COLLECT_GATE=$GATE
if [ -z "$COLLECT_GATE" ]; then step collect final || COLLECT_GATE=collect; else not_run collect "$GATE did not pass"; fi
if [ -z "$COLLECT_GATE" ]; then host_step copy-out copy_out; else not_run copy-out "$COLLECT_GATE did not pass"; fi

FREE_END=$(free_gib "$STORE") || FREE_END=unknown
LOAD_END=$(load)
if [ "$KEEP" = 1 ]; then
  CLEANED=1
  echo "kept (--keep): the container $NAME, and $STAGE"
  [ "$CONTAINER_MADE" = 1 ] && echo "  enter:   container exec --interactive --tty $NAME bash"
  echo "  one step again:  sh $HERE/run.sh --only STEP --container $NAME"
  if [ "$CACHE_MODE" = cached ]; then
    echo "  delete:  container delete --force $NAME   (it has the build cache $CACHE_NAME mounted: no run with the cache starts before)"
  else
    echo "  delete:  container delete --force $NAME && container volume delete $NAME"
  fi
else
  host_step cleanup delete_all
  CLEANED=1
  rm -rf "$STAGE"
  [ "$LOCK_HELD" = 1 ] && lock_release "$LOCK_DIR"
  LOCK_HELD=0
fi
}

if [ -n "$ONLY" ]; then only_run; else full_run; fi

# -- the result file ----------------------------------------------------------------------------------------------------
ENDED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
PREPARE_LOG=$(awk -F '\t' '$1=="prepare" { print $4 }' "$TABLE" | tail -n 1)
CACHE_STATE=
[ -n "$PREPARE_LOG" ] && CACHE_STATE=$(sed -n 's/^FACT cache=//p' "$PREPARE_LOG" 2>/dev/null | head -n 1)
CHECKOUT_STATE=
[ -n "$PREPARE_LOG" ] && CHECKOUT_STATE=$(sed -n 's/^FACT checkout=//p' "$PREPARE_LOG" 2>/dev/null | head -n 1)
if [ -n "$ONLY" ]; then CACHE_LINE="as the kept container has it (--only)"
elif [ "$CACHE_MODE" = cached ]; then CACHE_LINE="$CACHE_NAME, ${CACHE_STATE:-state unknown: the prepare step did not say}"
else CACHE_LINE="none ($CACHE_WHY)"; fi
[ -n "$DROPPED" ] && CACHE_LINE="$CACHE_LINE; deleted, made for another key:$DROPPED"
CACHE_HINT=
if [ "$CACHE_MODE" = cached ] && [ -z "$ONLY" ]; then
  CACHE_HINT="this run used the build cache $CACHE_NAME${CACHE_STATE:+ (${CACHE_STATE%% *})}; to rule the cache out:  sh $HERE/run.sh --fresh"
fi
# shellcheck disable=SC2086
if all_passed "$TABLE" $EXPECTED; then VERDICT=PASSED; CODE=0
elif only_skipped "$TABLE" $EXPECTED; then VERDICT="INCOMPLETE (no step failed; a step marked SKIP did not run its tests)"; CODE=1
else VERDICT=FAILED; CODE=1; fi
LIMITS=
for s in $EXPECTED; do LIMITS="$LIMITS $s=$(limit_of "$s")"; done
{
  echo "procession: the Linux test run"
  echo "RESULT: $VERDICT"
  echo
  if [ -n "$ONLY" ]; then
    echo "THIS IS ONE STEP, $ONLY, RUN AGAIN IN THE KEPT CONTAINER $NAME (--only): not a run of the whole. The checkout inside"
    echo "is the commit of the run that kept the container; the checkout and commit named below are what the Mac has now, and"
    echo "the image and the sizes below are this call's defaults, not read from the container."
    echo
  fi
  echo "checkout:      $CHECKOUT"
  echo "commit:        $COMMIT"
  if [ "$DIRTY" = 0 ]; then echo "tracked files: all as in the commit"; else echo "tracked files: $DIRTY DIFFER FROM THE COMMIT AND WERE NOT TESTED (--head-only)"; fi
  echo "untracked:     $UNTRACKED file(s) on the Mac that are not in the commit and were not tested"
  if [ -n "$ONLY" ]; then echo "run:           one step (--only)"
  elif [ -n "$OMITTED" ]; then echo "run:           the default; not part of this run (--full adds them): $OMITTED"
  else echo "run:           full (--full)"; fi
  echo "build cache:   $CACHE_LINE"
  [ -z "$CHECKOUT_STATE" ] || echo "checkout in:   $CHECKOUT_STATE"
  echo "driver:        $HERE/run.sh"
  echo "started:       $STARTED"
  echo "ended:         $ENDED"
  echo "on the Mac:    $(uname -srm); container tool: $(run_limited 60 "$CONTAINER" --version 2>&1 | head -n 1)"
  echo "free space:    $FREE_START GiB at the start, $FREE_END GiB at the end ($STORE)"
  echo "load average:  $LOAD_START at the start, $LOAD_END at the end"
  echo "image:         $IMAGE (Rust $RUST; what the tool says of it, its digest included: image-inspect.json beside this file)"
  if [ "$CACHE_MODE" = cached ]; then echo "container:     $NAME, $CPUS processors, $MEMORY memory, work volume: the build cache (at most $CACHE_SIZE)"
  else echo "container:     $NAME, $CPUS processors, $MEMORY memory, work volume $WORK_SIZE"; fi
  [ -z "$CPUS_NOTE" ] || echo "               ($CPUS_NOTE)"
  echo "step limits:  $LIMITS (seconds)"
  echo
  echo "inside the container (written by the prepare step):"
  if [ -n "$PREPARE_LOG" ] && grep -q '^FACT ' "$PREPARE_LOG" 2>/dev/null; then
    grep '^FACT ' "$PREPARE_LOG" | sed 's/^FACT /    /'
    echo "    (the architecture above is this run's. The owner's earlier runs by hand were on x86-64 Debian; a result of this"
    echo "     run says nothing about x86-64.)"
  else
    echo "    UNKNOWN: the prepare step did not get as far as writing kernel and architecture"
  fi
  echo
  echo "steps:"
  print_steps "$TABLE" | sed 's/^/    /'
  [ -z "$OMITTED" ] || echo "    not part of this run: $OMITTED"
  [ -z "$LOW" ] || echo "    $LOW"
  [ "$CODE" = 0 ] || [ -z "$CACHE_HINT" ] || echo "    $CACHE_HINT"
  echo
  echo "the commands, to repeat a step by hand in a kept container (--keep), or with: sh ci/linux/run.sh --only STEP --container NAME"
  if [ -s "$COMMANDS" ]; then sed 's/^/    /' "$COMMANDS"; else echo "    (no step inside the container was started)"; fi
  echo
  if [ -s "$SKIPPED" ]; then
    echo "WARN: tests that said SKIPPED although every strict switch was set (they have no switch; they did not run):"
    sed 's/^/    /' "$SKIPPED"
  else
    echo "SKIPPED lines in the test logs: none"
  fi
  echo
  echo "the logs, whole, in the order of the steps:"
  awk -F '\t' '{ print $1 "\t" $2 "\t" $4 }' "$TABLE" | while IFS='	' read -r lname status log; do
    echo
    echo "==================== $lname: $status ($log)"
    if [ -s "$log" ]; then cat "$log"; else echo "(it printed nothing)"; fi
  done
} > "$RESULT"
chmod 0644 "$RESULT"

echo
print_steps "$TABLE"
[ -z "$OMITTED" ] || echo "not part of this run (--full adds them): $OMITTED"
[ -s "$SKIPPED" ] && { echo "WARN: SKIPPED lines without a strict switch:"; sed 's/^/    /' "$SKIPPED"; }
echo "RESULT: $VERDICT   ($RESULT)"
[ "$CODE" = 0 ] || [ -z "$CACHE_HINT" ] || echo "$CACHE_HINT"
exit "$CODE"
