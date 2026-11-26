#!/bin/sh
# The Linux test run of the workspace, on the Mac, in a fresh container of Apple's `container` tool.
#   sh ci/linux/run.sh [OPTIONS] [CHECKOUT]
# CHECKOUT is a checkout of the repository (default: the one this script lies in). What is tested is its commit (HEAD).
#
# THE CONTAINER PART OF THIS HAS NEVER RUN. It was written where the tool cannot run; the commands were taken from the tool's
# documentation for release 1.1.0 (README.md says which flags were read there and which are inferred). What was run: `sh -n`,
# the helpers in lib.sh, and this script's own flow against a stand-in for the tool (tests/run-tests.sh).
#
# What it does, in order (each a step with its own log and its own PASS or FAIL):
#   image          container build: Debian 13, the Rust toolchain, the tools (Containerfile)
#   start          a work volume and a fresh container
#   copy-in        the commit as a git bundle, and the scripts of inside/, as one tar file
#   unpack         unpacked inside
#   prepare        root: checks the image, clones the commit as the user `builder`, writes down kernel and architecture
#   fetch          builder: cargo fetch --locked (the only step that uses the network inside)
#   test-umask-022, test-umask-002, test-umask-077
#                  builder: cargo test --workspace --offline --no-fail-fast, with every strict switch set
#   clippy         builder: cargo clippy --workspace --all-targets --offline -- -D warnings
#   clippy-sets    builder: crates/p-act/proposals/clippy-sets.sh (clippy per feature set of ci/clippy-sets.txt, the sweep's list too)
#   pact-guard     builder: cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order
#   probe-test-verbs
#                  builder: cargo test -p p-robe --offline --features test-verbs --no-fail-fast (the test targets that need the feature)
#   player-service builder: cargo test -p p-layer --offline --features service-tests --no-fail-fast (player service, its tests)
#   reserve-engine builder: cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests
#                  --no-fail-fast (the repository engine's tests, restic among them)
#   admin-check    root: crates/p-age/proposals/admin-group-check/check-administrators.sh
#   admin-undo     root: its undo, and a look for leftovers
#   syslog         root: rsyslogd started and proved (probe's audit line needs a syslog; there is no journald here)
#   stage-a1, stage-a2, stage-a3
#                  root: crates/p-robe/proposals/stage1/a1-prepare.sh, a2-check-rule.sh, a3-run-cross.sh
#   stage-a-undo   root: its undo.sh, and a look for leftovers
#   usher-linux-rt root: cargo test -p p-usher --offline --test linux_rt (SCHED_FIFO, CAP_SYS_NICE); a test that skipped itself is SKIP
#   package        only with --package: builder: ci/package/package.sh (release binaries as an archive with digests, into the result)
#   collect        root: what the container holds for the result, packed
#   copy-out       the packed file copied to the Mac
#   cleanup        the container and the volume deleted (not with --keep)
# A step that depends on one that did not pass is NOT-RUN, which counts as not passed. A step whose command passed but whose
# tests did not run is SKIP, which counts as not passed either (RESULT: INCOMPLETE).
#
# Exit code: 0 only if every step passed; 1 if a step failed, was not run or was skipped; 2 if it could not start (a STOP line says why).
# It writes only into the result directory, and into the tool's own store (the image, and the container and volume it deletes
# again). The checkout is only read.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/lib.sh"

usage() {
  cat <<'USAGE'
usage: sh ci/linux/run.sh [OPTIONS] [CHECKOUT]
  CHECKOUT          a checkout of the repository; default: the one this script lies in. Its commit (HEAD) is tested.
  --out DIR         where the result goes: a directory that does not exist yet, or an empty one.
                    Default: a new directory under $TMPDIR.
  --rust X.Y.Z      the Rust toolchain in the image (default 1.97.0; the workspace's lowest is 1.91.0)
  --cpus N          processors for the container (default: all of this Mac's)
  --memory SIZE     memory for the container, as the tool takes it, e.g. 8g (default 8g; the tool's own default is 1g)
  --work-size SIZE  size of the work volume that holds the checkout, the crates and target/ (default 60g)
  --head-only       test the commit although tracked files differ from it (the changes are NOT tested; the result says so).
                    Without this, a checkout with such changes is refused.
  --package         also run the step `package` after the tests: ci/package/package.sh as the builder, release binaries of
                    the commit for the container's architecture as an archive with digests. It comes back in results.tar
                    under out/package/. Without this the step is not part of a run.
  --keep            keep the container and the volume afterwards, for looking; the commands to enter and delete are printed
  --only STEP --container NAME
                    run ONE step again in a container that an earlier run kept (--keep; NAME is the name that run printed).
                    The scripts of inside/ are copied in afresh first, so a script that was corrected is the one that runs;
                    the checkout inside stays the commit of the kept run. Nothing is built, started or deleted.
                    STEP is one of: prepare fetch test-umask-022 test-umask-002 test-umask-077 clippy clippy-sets pact-guard probe-test-verbs
                    player-service reserve-engine admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt package collect
  -h, --help        this text
The result: DIR/RESULT.txt (PASS, SKIP or FAIL per step, the commit, the image, kernel and architecture, and every log), with the
logs also as files in DIR/logs/.
USAGE
}

# -- arguments ----------------------------------------------------------------------------------------------------------
CONTAINER=${CONTAINER_BIN:-container}   # the tool; the tests put a stand-in here
RUST=1.97.0
OUT=
CPUS=
MEMORY=8g
WORK_SIZE=60g
HEAD_ONLY=0
KEEP=0
PACKAGE=0
ONLY=
KEPT=
CHECKOUT=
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
    --only) [ "$#" -ge 2 ] || stop "--only needs the name of a step"; ONLY=$2; shift 2 ;;
    --container) [ "$#" -ge 2 ] || stop "--container needs the name of a kept container"; KEPT=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "unknown option: $1 (sh ci/linux/run.sh --help)" ;;
    *) [ -z "$CHECKOUT" ] || stop "one checkout only: $CHECKOUT and $1"; CHECKOUT=$1; shift ;;
  esac
done

# -- preconditions (nothing changed yet) ----------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this runs on the Mac (Apple's container tool); this is $(uname -s)"
for tool in git tar cksum awk sed grep tail tr wc mktemp date cp sysctl; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed"
done
command -v "$CONTAINER" >/dev/null 2>&1 || stop "the container tool is not on the PATH: $CONTAINER"
valid_rust_version "$RUST" || stop "--rust wants a version of three numbers such as 1.97.0, not: $RUST"
if [ -z "$CPUS" ]; then CPUS=$(sysctl -n hw.ncpu 2>/dev/null) || stop "cannot read the number of processors (sysctl -n hw.ncpu); give --cpus"; fi
valid_count "$CPUS" || stop "--cpus wants a whole number above zero, not: $CPUS"
valid_size "$MEMORY" || stop "--memory wants a size such as 8g, not: $MEMORY"
valid_size "$WORK_SIZE" || stop "--work-size wants a size such as 60g, not: $WORK_SIZE"
if [ -n "$ONLY" ] || [ -n "$KEPT" ]; then
  { [ -n "$ONLY" ] && [ -n "$KEPT" ]; } || stop "--only STEP and --container NAME go together: one step, in the container an earlier run kept with --keep"
  step_script "$ONLY" >/dev/null || stop "--only: $ONLY is not a step inside the container; the steps are: $INSIDE_STEPS"
  case "$KEPT" in *[!A-Za-z0-9._-]*) stop "--container: not a container's name: $KEPT" ;; esac
  [ "$KEEP" = 0 ] || stop "--keep has no meaning with --only: a kept container is never deleted by it"
fi
for f in Containerfile lib.sh inside/step.sh inside/common.sh inside/prepare.sh inside/facts.sh inside/clone-bundle.sh inside/user-step.sh inside/root-step.sh; do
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
if [ "$PACKAGE" = 1 ] || [ "$ONLY" = package ]; then
  [ -n "$ONLY" ] || git -C "$CHECKOUT" cat-file -e "HEAD:ci/package/package.sh" 2>/dev/null || stop "the commit $COMMIT of $CHECKOUT has no ci/package/package.sh: --package needs it"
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
STATUS=$("$CONTAINER" system status 2>&1); RC=$?
if [ "$RC" != 0 ]; then
  echo "STOP: the container services do not answer ($CONTAINER system status). Start them with:  container system start" >&2
  echo "    exit code: $RC" >&2
  if [ -n "$STATUS" ]; then printf '%s\n' "$STATUS" | sed 's/^/    | /' >&2; else echo "    | (it printed nothing)" >&2; fi
  exit 2
fi

# -- the result directory (the first change; everything this run writes on the Mac is under it) -----------------------------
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
mkdir -m 0755 "$LOGS" "$STAGE" || stop "cannot make $LOGS and $STAGE"
: > "$TABLE"; : > "$SKIPPED"
chmod 0644 "$TABLE" "$SKIPPED"

IMAGE=$(image_tag "$RUST" "$HERE/Containerfile") || stop "cannot make the image's name from $HERE/Containerfile"
NAME="procession-ci-$(date +%Y%m%d-%H%M%S)-$$"
[ -z "$ONLY" ] || NAME=$KEPT
COMMANDS=$OUT/commands.txt
: > "$COMMANDS"; chmod 0644 "$COMMANDS"
STARTED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
CONTAINER_MADE=0
VOLUME_MADE=0
CLEANED=0
NUMBER=0
EXPECTED=

echo "result directory: $OUT"
if [ -n "$ONLY" ]; then
  echo "one step, $ONLY, in the kept container $NAME (its checkout is the commit of the run that kept it, whatever $CHECKOUT is at now)"
else
  echo "checkout: $CHECKOUT at $COMMIT"
  [ "$DIRTY" = 0 ] || echo "NOTE: $DIRTY tracked file(s) differ from the commit and are NOT tested (--head-only)"
  [ "$UNTRACKED" = 0 ] || echo "NOTE: $UNTRACKED untracked file(s) are not part of the commit and are NOT tested"
  echo "image: $IMAGE   container: $NAME"
fi

# -- deleting what was made -------------------------------------------------------------------------------------------
# delete_all: the container, then the volume (a volume in use cannot be deleted). Prints what it did; returns 1 if either stays.
delete_all() {
  left=0
  if [ "$CONTAINER_MADE" = 1 ]; then
    if "$CONTAINER" delete --force "$NAME"; then echo "deleted the container $NAME"; CONTAINER_MADE=0
    else echo "COULD NOT delete the container $NAME; by hand:  container delete --force $NAME"; left=1; fi
  fi
  if [ "$VOLUME_MADE" = 1 ]; then
    if "$CONTAINER" volume delete "$NAME"; then echo "deleted the volume $NAME"; VOLUME_MADE=0
    else echo "COULD NOT delete the volume $NAME; by hand:  container volume delete $NAME"; left=1; fi
  fi
  return "$left"
}
# If the run is cut short (Ctrl-C, or an error of this script), nothing stays behind unless --keep was given.
on_exit() {
  rc=$?
  trap - EXIT INT TERM HUP
  if [ "$CLEANED" != 1 ] && [ "$KEEP" != 1 ]; then
    echo "the run ended early: deleting what it made"
    delete_all
    rm -rf "$STAGE"
  fi
  exit "$rc"
}
trap on_exit EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# -- running and recording steps ----------------------------------------------------------------------------------------
# GATE: empty while everything the next step depends on passed; else the name of the step that did not.
GATE=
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
# host_step NAME COMMAND...: a step that is a command on the Mac; its exit code is the command's own.
host_step() {
  begin "$1"; shift
  "$@" > "$LOG" 2>&1
  rc=$?
  if [ "$rc" = 0 ]; then finish PASS "exit code 0"; return 0; fi
  finish FAIL "exit code $rc"; return 1
}
# inside_step NAME COMMAND...: a step inside the container. The result is the result line the step itself wrote as its last
# line (inside/step.sh); the exit code of `container exec` is written down beside it and decides nothing.
inside_step() {
  begin "$1"; shift
  "$CONTAINER" exec "$NAME" "$@" > "$LOG" 2>&1
  exec_rc=$?
  # For the result: how the driver started the step, and the exact command the step says it ran inside.
  {
    echo "$STEP"
    if [ "$STEP" = unpack ]; then echo "    from the Mac:  container exec $NAME sh -c '...'   (in run.sh: list /ci, unpack /ci/in.tar there)"
    else echo "    from the Mac:  container exec $NAME $*"; fi
    commands_of "$LOG" | sed 's/^/    inside, as root:  /'
  } >> "$COMMANDS"
  if rc=$(result_rc "$LOG" "$STEP"); then
    if [ "$rc" = 0 ]; then
      why=$(skip_reason "$LOG")
      if [ -n "$why" ]; then finish SKIP "$why"; else finish PASS "exit code 0"; fi
      return 0
    fi
    finish FAIL "exit code $rc"; return 1
  fi
  finish FAIL "no result line at the end of its output: the step did not finish (container exec exited $exec_rc)"
  return 1
}
# step NAME: the step's script of inside/ (step_script in lib.sh says which), through step.sh, which writes the result line.
step() {
  name=$1
  words=$(step_script "$name") || stop "run.sh names a step that lib.sh does not know: $name"
  # shellcheck disable=SC2086
  set -- $words
  script=$1; shift
  inside_step "$name" sh /ci/inside/step.sh "$name" sh "/ci/inside/$script" "$@"
}
# gated NAME: run the step unless something it depends on did not pass.
gated() {
  if [ -n "$GATE" ]; then not_run "$1" "$GATE did not pass"; return 1; fi
  step "$1"
}
# note_skipped: the SKIPPED lines of the step that just ran, for the result (tests that have no strict switch).
note_skipped() {
  found=$(skipped_lines "$LOG") || return 0
  [ -n "$found" ] || return 0
  { echo "in $STEP ($LOG):"; printf '%s\n' "$found" | sed 's/^/    /'; } >> "$SKIPPED"
}

# -- the steps on the Mac: image, container, the commit copied in ---------------------------------------------------------
build_image() {
  echo "$CONTAINER build --progress plain --tag $IMAGE --file $HERE/Containerfile --build-arg RUST_VERSION=$RUST $HERE"
  "$CONTAINER" build --progress plain --tag "$IMAGE" --file "$HERE/Containerfile" --build-arg "RUST_VERSION=$RUST" "$HERE"
}
start_container() {
  echo "$CONTAINER volume create -s $WORK_SIZE $NAME"
  VOLUME_MADE=1
  "$CONTAINER" volume create -s "$WORK_SIZE" "$NAME" || { echo "the volume was not made"; VOLUME_MADE=0; return 1; }
  # --init: a small first process that reaps orphans (the undo scripts wait for processes to be gone). sleep keeps it alive.
  echo "$CONTAINER run --detach --init --name $NAME --cpus $CPUS --memory $MEMORY --volume $NAME:/work $IMAGE sleep infinity"
  CONTAINER_MADE=1
  "$CONTAINER" run --detach --init --name "$NAME" --cpus "$CPUS" --memory "$MEMORY" --volume "$NAME:/work" "$IMAGE" sleep infinity
}
copy_in() {
  cp -R "$HERE/inside" "$STAGE/inside" || return 1
  # ustar, and no Apple metadata files: what GNU tar inside unpacks without remarks.
  if [ -n "$ONLY" ]; then
    # One step in a kept container: the scripts only. The commit inside stays the one the kept run cloned.
    COPYFILE_DISABLE=1 tar --format ustar -cf "$STAGE/in.tar" -C "$STAGE" inside || return 1
  else
    stage_bundle "$CHECKOUT" "$STAGE/head.bundle" || { echo "git bundle create failed for $CHECKOUT"; return 1; }
    COPYFILE_DISABLE=1 tar --format ustar -cf "$STAGE/in.tar" -C "$STAGE" head.bundle inside || return 1
  fi
  ls -l "$STAGE/in.tar"
  echo "$CONTAINER cp $STAGE/in.tar $NAME:/ci/"
  "$CONTAINER" cp "$STAGE/in.tar" "$NAME:/ci/"
}
copy_out() {
  echo "$CONTAINER cp $NAME:/ci/results.tar $OUT/"
  "$CONTAINER" cp "$NAME:/ci/results.tar" "$OUT/" || return 1
  [ -s "$OUT/results.tar" ] || { echo "the copy reported success, and $OUT/results.tar is not there or is empty"; ls -la "$OUT"; return 1; }
  ls -l "$OUT/results.tar"
  [ "$PACKAGE" = 0 ] || echo "the archive of the package step:  tar -xf $OUT/results.tar -C $OUT out/package"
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
  echo "the container $NAME is as kept; delete it with:  container delete --force $NAME && container volume delete $NAME"
}

# -- the full run ---------------------------------------------------------------------------------------------------------
full_run() {
host_step image build_image || GATE=image
# What the tool says the image is (its digest is in there), kept whole: no member of it is picked out by a guessed name.
if [ -z "$GATE" ]; then
  "$CONTAINER" image inspect "$IMAGE" > "$OUT/image-inspect.json" 2>&1 || echo "note: container image inspect failed; see $OUT/image-inspect.json"
fi
if [ -z "$GATE" ]; then host_step start start_container || GATE=start; else not_run start "$GATE did not pass"; fi
if [ -z "$GATE" ]; then host_step copy-in copy_in || GATE=copy-in; else not_run copy-in "$GATE did not pass"; fi
if [ -z "$GATE" ]; then unpack || GATE=unpack; else not_run unpack "$GATE did not pass"; fi

# -- the steps inside ---------------------------------------------------------------------------------------------------
gated prepare || GATE=${GATE:-prepare}
gated fetch || GATE=${GATE:-fetch}
# From here a failure stops only what depends on it: the three test runs, clippy and the guard are each run whatever the others say.
for mask in 022 002 077; do
  gated "test-umask-$mask"
  [ -z "$GATE" ] && note_skipped
done
gated clippy
gated clippy-sets
gated pact-guard
gated probe-test-verbs
[ -z "$GATE" ] && note_skipped
gated player-service
[ -z "$GATE" ] && note_skipped
gated reserve-engine
[ -z "$GATE" ] && note_skipped

# The administrators' group check; its undo runs whenever the check was started, passed or not.
gated admin-check
gated admin-undo

# Stage A: each script only after the one before it ended well (the runbook's order); the undo whenever a1 was started.
STAGE_GATE=$GATE
stage_a() {
  if [ -n "$STAGE_GATE" ]; then not_run "$1" "$STAGE_GATE did not pass"; return 1; fi
  step "$1" || { STAGE_GATE=$1; return 1; }
}
stage_a syslog
A1_STARTED=0
[ -z "$STAGE_GATE" ] && A1_STARTED=1
stage_a stage-a1
stage_a stage-a2
stage_a stage-a3
if [ "$A1_STARTED" = 1 ]; then step stage-a-undo; else not_run stage-a-undo "stage-a1 was not started"; fi

# As root, and after every step that builds as the builder: it shares CARGO_HOME with them.
gated usher-linux-rt
[ -z "$GATE" ] && note_skipped

# Opt-in (--package): the release archive of the commit, after everything that tests; it lands in what collect packs.
[ "$PACKAGE" = 1 ] && gated package

# -- what the container holds, and the end --------------------------------------------------------------------------------
COLLECT_GATE=$GATE
if [ -z "$COLLECT_GATE" ]; then step collect || COLLECT_GATE=collect; else not_run collect "$GATE did not pass"; fi
if [ -z "$COLLECT_GATE" ]; then host_step copy-out copy_out; else not_run copy-out "$COLLECT_GATE did not pass"; fi

if [ "$KEEP" = 1 ]; then
  CLEANED=1
  echo "kept (--keep): the container and the volume $NAME, and $STAGE"
  [ "$CONTAINER_MADE" = 1 ] && echo "  enter:   container exec --interactive --tty $NAME bash"
  echo "  one step again:  sh $HERE/run.sh --only STEP --container $NAME"
  echo "  delete:  container delete --force $NAME && container volume delete $NAME"
else
  host_step cleanup delete_all
  CLEANED=1
  rm -rf "$STAGE"
fi
}

if [ -n "$ONLY" ]; then only_run; else full_run; fi

# -- the result file ----------------------------------------------------------------------------------------------------
ENDED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
PREPARE_LOG=$(awk -F '\t' '$1=="prepare" { print $4 }' "$TABLE" | tail -n 1)
# shellcheck disable=SC2086
if all_passed "$TABLE" $EXPECTED; then VERDICT=PASSED; CODE=0
elif only_skipped "$TABLE" $EXPECTED; then VERDICT="INCOMPLETE (no step failed; a step marked SKIP did not run its tests)"; CODE=1
else VERDICT=FAILED; CODE=1; fi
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
  echo "driver:        $HERE/run.sh"
  echo "started:       $STARTED"
  echo "ended:         $ENDED"
  echo "on the Mac:    $(uname -srm); container tool: $("$CONTAINER" --version 2>&1 | head -n 1)"
  echo "image:         $IMAGE (Rust $RUST; what the tool says of it, its digest included: image-inspect.json beside this file)"
  echo "container:     $NAME, $CPUS processors, $MEMORY memory, work volume $WORK_SIZE"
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
  awk -F '\t' '{ print $1 "\t" $2 "\t" $4 }' "$TABLE" | while IFS='	' read -r name status log; do
    echo
    echo "==================== $name: $status ($log)"
    if [ -s "$log" ]; then cat "$log"; else echo "(it printed nothing)"; fi
  done
} > "$RESULT"
chmod 0644 "$RESULT"

echo
print_steps "$TABLE"
[ -s "$SKIPPED" ] && { echo "WARN: SKIPPED lines without a strict switch:"; sed 's/^/    /' "$SKIPPED"; }
echo "RESULT: $VERDICT   ($RESULT)"
exit "$CODE"
