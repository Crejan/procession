#!/bin/sh
# The Mac half of the release's dry run: what release.yml's job build-arm64-darwin runs on the runner, in the checkout of the
# commit it was started for (a push to agent/candidate, or a dispatch on it):
#   sh ci/package/mac-dry-run.sh --out DIR [--repo OWNER/NAME] [--team TEAMID] [--holder-profile PATH]
# The Mac archive is built once, here, and promoted: ci/package/release.sh signs and publishes the bytes this makes, after it
# checked them against the digest GitHub recorded for the artifact. Nothing is built again on the operator's Mac. In this
# order; whatever fails is a STOP, with a line NOT DONE, exit code 1, and the job is red:
#   1. the commit: HEAD of this checkout, no tracked file changed (and GITHUB_SHA, where set, is HEAD); the repository (the
#      one that --repo or GITHUB_REPOSITORY names, else the checkout's remote); the team and the key holder's profile
#      (mac-values.sh: the options, else ~/procession-archives/mac-release.values, which the runner's start puts in the
#      account's home; nothing is asked: the input is empty)
#   2. the release's name, fixed here and baked into the archive: the tag release-* that GitHub has on this commit, else
#      release-<today>, else the next free release-<today>-N, by GitHub's tags (read anonymously, no token). The promotion takes
#      this name whatever day it runs, and stops where the name has been taken by another commit meanwhile
#   3. the compile: build-mac.sh --compile-only, so that a fault of the Mac's compiler stops the run before the long tests
#   4. the Mac's tests: every step `sh ci/sweep/sweep.sh --test-steps` of the commit names, as `--step NAME` runs it, in a clone
#      of the commit, each ended after TEST_LIMIT, with nothing on the input. A red step stops the run (a STOP naming the
#      failing tests) only where the gate's list, ci/package/release-gate.list of the commit, names it. Every other red step
#      or test is REPORTED, in the output, the summary and the record, and the run goes on (the operator's decision of
#      2026-12-16, doc/adr/a-red-test-stops-a-step-only-where-it-protects-a-confirmed-durable-property.md). A step that
#      says SKIPPED did not run: it is listed as not run
#   5. the archive and the wheel: build-mac.sh --dry-run, unsigned, from the build tree of steps 3 and 4, with the name of step 2
#   6. DIR, the artifact's content, and nothing else: the archive, the wheel, SHA256SUMS of exactly their two lines and
#      mac-tests.txt, the record of step 4 (a first line, then `red, reported: ...` and `not run: ...` lines). The digests
#      are checked, and BUILD-INFO of the archive names the commit and "release: NAME". The two SHA256SUMS lines go into the
#      output (lines `procession-sha256sums: ...`) and the summary: release.sh compares them with the artifact it downloads
# It makes no attestation and reaches nothing of GitHub but that read: the job has no secret and no write permission.
# It writes in ~/procession-archives (what build-mac.sh writes, and the logs of this run), a temporary directory /tmp/rt.XXXXXX
# removed when the run ends, and DIR. Exit code: 0 DIR is complete; 1 a step stopped; 2 it could not start.
set -u
umask 022
# The build keeps the locale this was started with; what this script itself reads of a tool's output is in C.
unset START_LC_ALL CDPATH
if [ "${LC_ALL+set}" = set ]; then START_LC_ALL=$LC_ALL; fi
LC_ALL=C
export LC_ALL

WORKFLOW=.github/workflows/release.yml
# How long one read of GitHub's tags may take, and how long cargo fetch and each step of the Mac's tests may, in seconds.
CALL_LIMIT=60
TEST_LIMIT=3600
XCODE_APP=/Applications/Xcode.app/Contents/Developer

LEFT="nothing was kept"
RC=2
STEP=''
stop() {
  trap - HUP INT TERM
  echo "STOP: $*"
  echo "NOT DONE: $LEFT"
  exit "$RC"
}
# stop_with FILE WORDS: a STOP after what a tool printed.
stop_with() {
  file=$1; shift
  if [ -s "$file" ]; then sed 's/^/    | /' "$file"; else echo "    | (it printed nothing)"; fi
  stop "$@"
}

usage() {
  cat <<'USAGE'
usage, in the checkout of procession at the commit of the dry run, on the runner's Mac:
  sh ci/package/mac-dry-run.sh --out DIR [--repo OWNER/NAME] [--team TEAMID] [--holder-profile PATH]
DIR is new or empty; it becomes the artifact arm64-darwin: the archive, the wheel, SHA256SUMS and mac-tests.txt.
USAGE
}

OUT='' REPO='' TEAM='' HOLDER_PROFILE='' TAG=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--out needs a directory"; OUT=$2; shift 2 ;;
    --repo) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--repo needs OWNER/NAME"; REPO=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--team needs a team's id"; TEAM=$2; shift 2 ;;
    --holder-profile) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--holder-profile needs the path of a file"; HOLDER_PROFILE=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) stop "an option this script does not have (sh ci/package/mac-dry-run.sh --help)" ;;
  esac
done
[ -n "$OUT" ] || stop "--out DIR is needed"
case "$OUT" in /*) ;; *) stop "--out takes an absolute path" ;; esac

# -- preconditions (nothing written yet) -------------------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this is no Mac"
[ "$(uname -m)" = arm64 ] || stop "this Mac is not arm64, and the archive is for arm64"
[ "$(id -u)" != 0 ] || stop "run this in an account of its own, not as root"
# build-mac.sh looks cargo and rustc up on the PATH this was started with.
START_PATH=$PATH
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
for tool in git tee date sed grep awk cut tail head tr cat sort mkdir mktemp mv rm cp env dirname sleep perl ps tar shasum; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
case "${HOME:-}" in /*) ;; *) stop "HOME is not set" ;; esac
[ -d "$HOME" ] || stop "HOME is not a directory"
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
[ "$(git -C "$TOP" rev-parse --show-toplevel 2> /dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"
. "$TOP/ci/package/mac-values.sh" || stop "cannot read $TOP/ci/package/mac-values.sh"
GATE_LIST=$TOP/ci/package/release-gate.list
awk 'NF >= 3 && $1 !~ /^#/ { n++ } END { exit !n }' "$GATE_LIST" 2> /dev/null \
  || stop "$GATE_LIST is not there or names no step (a line: step, property, words): without it no red test would stop the release"
if [ -L "$OUT" ] || { [ -e "$OUT" ] && [ ! -d "$OUT" ]; }; then stop "$OUT is not a directory"; fi
if [ -d "$OUT" ] && [ -n "$(ls -A "$OUT")" ]; then stop "$OUT is not empty: the artifact holds this run's files only"; fi

ARCHIVES=$HOME/procession-archives
LOGS=$ARCHIVES/dry-run-logs
mkdir -p "$LOGS" "$OUT" || stop "cannot make $LOGS and $OUT"
LOG=$LOGS/dry-run-$(date +%Y%m%d-%H%M%S)-$$.log
: > "$LOG" || stop "cannot write $LOG"

# spent SINCE: the time since then, in words.
spent() {
  s=$(($(date +%s) - $1))
  if [ "$s" -lt 60 ]; then echo "$s s"; else echo "$((s / 60)) min $((s % 60)) s"; fi
}
step() { STEP=$1; STEP_AT=$(date +%s); echo "== $1. $2"; }
done_step() {
  line="step $STEP: $1 ($(spent "$STEP_AT"))"
  echo "   $line"
  echo "$line" >> "$WORK/steps"
  STEP=''
}
# at_end: of every end of a run: the steps with their times, and what this run made outside DIR and its logs.
at_end() {
  if [ -n "$STEP" ]; then echo "step $STEP: stopped ($(spent "$STEP_AT"))" >> "$WORK/steps"; fi
  if [ -s "$WORK/steps" ]; then
    echo "the steps of this run:"
    sed 's/^/   /' "$WORK/steps"
  fi
  [ -z "$TEST_CLONE" ] || rm -rf "${TEST_CLONE:?}"
  [ -z "$TEST_TMP" ] || rm -rf "${TEST_TMP:?}"
  rm -rf "${WORK:?}"
}

# limited SECONDS COMMAND...: COMMAND; where it has not ended after SECONDS, it and all it started are ended, a line on
# stderr says so and the exit code is 124. macOS has no timeout command: perl stays its parent.
limited() {
  perl -e '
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
  ' "$@"
}

# in_clone COMMAND...: COMMAND in the clone for the tests, ended after TEST_LIMIT, with nothing on its input, the build tree
# of the compile (TEST_TREE), the PATH and the locale this script was started with and the Xcode build-mac.sh would take.
in_clone() {
  (
    cd "$TEST_CLONE/src" || exit 1
    unset CARGO_BUILD_TARGET RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER \
      SWEEP_SWIFT SSH_AUTH_SOCK SSH_AGENT_PID
    CARGO_TARGET_DIR=$TEST_TREE
    export CARGO_TARGET_DIR
    GIT_CONFIG_COUNT=2 GIT_CONFIG_KEY_0=commit.gpgsign GIT_CONFIG_VALUE_0=false GIT_CONFIG_KEY_1=tag.gpgsign GIT_CONFIG_VALUE_1=false
    export GIT_CONFIG_COUNT GIT_CONFIG_KEY_0 GIT_CONFIG_VALUE_0 GIT_CONFIG_KEY_1 GIT_CONFIG_VALUE_1
    TMPDIR=$TEST_TMP
    export TMPDIR
    if [ -z "${DEVELOPER_DIR:-}" ] && [ -d "$XCODE_APP" ]; then DEVELOPER_DIR=$XCODE_APP; export DEVELOPER_DIR; fi
    if [ "${START_LC_ALL+set}" = set ]; then LC_ALL=$START_LC_ALL; else unset LC_ALL; fi
    limited "$TEST_LIMIT" env PATH="$START_PATH" "$@" < /dev/null
  )
}

# build_mac OPTION: build-mac.sh for TAG and COMMIT, as this script was started: its PATH and its locale.
build_mac() {
  if [ "${START_LC_ALL+set}" = set ]; then
    env PATH="$START_PATH" LC_ALL="$START_LC_ALL" sh "$TOP/ci/package/build-mac.sh" "$TAG" "$1" "$COMMIT" \
      --repo "$REPO" --team "$TEAM" --holder-profile "$HOLDER_PROFILE" < /dev/null
  else
    env -u LC_ALL PATH="$START_PATH" sh "$TOP/ci/package/build-mac.sh" "$TAG" "$1" "$COMMIT" \
      --repo "$REPO" --team "$TEAM" --holder-profile "$HOLDER_PROFILE" < /dev/null
  fi
}

# compile_failed: names what failed and shows the compiler's errors, each with its file and line, from the logs.
compile_failed() {
  logs=$ARCHIVES/$TAG/mac-compile/log
  for name in fetch test package maturin wheel; do
    [ -f "$logs/$name.rc" ] && [ "$(cat "$logs/$name.rc")" != 0 ] || continue
    case "$name" in
      fetch) what="cargo fetch" ;;
      test) what="the test programs of the workspace" ;;
      package) what="package.sh: $(grep -e '^== ' -e '^FAIL: ' "$logs/$name" | tail -n 2 | tr '\n' ' ')" ;;
      *) what="wheel.sh" ;;
    esac
    echo "---- what failed: $what"
    echo "     the compiler's errors (all it printed: $logs/$name):"
    grep -E -A 1 '^error(\[|:)|(^|: )(fatal )?error:' "$logs/$name" | grep -v '^--$' | head -n 60 | sed 's/^/    | /'
  done
}

# gated STEP: whether the gate's list names the sweep step STEP, so that a red STEP stops the run.
gated() { awk -v s="$1" 'NF >= 3 && $1 !~ /^#/ && $1 == s { found = 1 } END { exit !found }' "$GATE_LIST"; }

# red_line STEP WORDS: one red thing of STEP: for the STOP where the list names STEP, else for the report.
red_line() {
  if gated "$1"; then echo "$2" >> "$WORK/stopping"; else echo "$2" >> "$WORK/reported"; fi
}

# red_step NAME CODE: sorts the red of the sweep step NAME: which of its steps were red, the first failing tests of each and
# its log, into $WORK/stopping where the gate's list names NAME and into $WORK/reported where it does not.
red_step() {
  if [ "$2" = 124 ]; then
    red_line "$1" "$1 did not end within $TEST_LIMIT s, log $TEST_LOGS/$1.out"
    return
  fi
  inner=$(awk '$2 == "exit" && $3 ~ /^[1-9]/ { print $1 }' "$TEST_LOGS/$1.out")
  for n in ${inner:-$1}; do
    f=$TEST_LOGS/$n.log
    [ -f "$f" ] || f=$TEST_LOGS/$1.out
    failing=$(grep -e '^test .* \.\.\. FAILED$' -e '^FAIL' -e '^error' "$f" | sed 's/^test \(.*\) \.\.\. FAILED$/\1/' | head -n 5 \
      | awk 'NR > 1 { printf ", " } { printf "%s", $0 }')
    red_line "$1" "$n: ${failing:-no failing test is named}, log $f"
  done
}

# mac_tests: every step of the Mac's tests; a STOP after the last where a step the gate's list names was red. Where none was,
# the red ones are reported and the record (RECORD) is written.
mac_tests() {
  TEST_LOGS=${LOG%.log}-tests
  mkdir "$TEST_LOGS" || stop "cannot make $TEST_LOGS"
  TEST_TREE=$ARCHIVES/$TAG/target
  clone=$ARCHIVES/$TAG/mac-test
  # Only this step makes a directory of this name, and nothing in it is more than a clone.
  if [ -d "$clone" ] && [ ! -L "$clone" ]; then rm -rf "${clone:?}" || stop "cannot remove $clone of an earlier run"; fi
  mkdir -p "$TEST_TREE" && mkdir "$clone" || stop "cannot make $clone"
  TEST_CLONE=$clone
  # A short name: the tests bind Unix sockets below it, and a socket's path has about 100 bytes.
  tmp=$(mktemp -d /tmp/rt.XXXXXX) || stop "cannot make a temporary directory under /tmp"
  case "$tmp" in /*/rt.??????) TEST_TMP=$tmp ;; *) stop "mktemp named \"$tmp\", which is no directory /tmp/rt.XXXXXX of this run's own" ;; esac
  { git clone --quiet --no-local --no-checkout "$TOP" "$TEST_CLONE/src" \
      && git -C "$TEST_CLONE/src" -c advice.detachedHead=false checkout --quiet --detach "$COMMIT"
  } > "$TEST_LOGS/clone.log" 2>&1 < /dev/null || stop_with "$TEST_LOGS/clone.log" "no clone of the commit $COMMIT could be made from $TOP"
  echo "   the logs: $TEST_LOGS"
  in_clone cargo fetch --locked > "$TEST_LOGS/fetch.log" 2>&1 || stop_with "$TEST_LOGS/fetch.log" "cargo fetch --locked failed"
  steps=$(in_clone sh ci/sweep/sweep.sh --test-steps 2> "$TEST_LOGS/steps.log") && [ -n "$steps" ] \
    || stop_with "$TEST_LOGS/steps.log" "ci/sweep/sweep.sh of the commit names no test step"
  # So that the Mac does not sleep for want of a person.
  awake=$(command -v caffeinate) && awake="$awake -i" || awake=''
  : > "$WORK/stopping"
  : > "$WORK/reported"
  for name in $steps; do
    echo "   $(date +%H:%M:%S) $name"
    began=$(date +%s)
    in_clone $awake sh ci/sweep/sweep.sh --step "$name" > "$TEST_LOGS/$name.out" 2>&1
    code=$?
    for f in "$TEST_TMP"/sweep/*.log; do
      [ -f "$f" ] || continue
      mv "$f" "$TEST_LOGS/" || stop "cannot keep $f"
    done
    if [ "$code" = 0 ]; then
      echo "            green ($(spent "$began"))"
    else
      sed 's/^/    | /' "$TEST_LOGS/$name.out"
      red_step "$name" "$code"
    fi
  done
  grep -h -E '^(SKIPPED|[a-z-]+ SKIPPED)' "$TEST_LOGS"/*.log "$TEST_LOGS"/*.out 2> /dev/null | sort -u > "$WORK/skipped"
  if [ -s "$WORK/reported" ]; then
    echo "RED, REPORTED, and they do not stop this release (the operator's decision of 2026-12-16; the gate's list is ci/package/release-gate.list):"
    sed 's/^/   /' "$WORK/reported"
  fi
  if [ -s "$WORK/stopping" ]; then
    stop "the tests of this Mac are red where the gate's list names them: $(awk 'NR > 1 { printf ". " } { printf "%s", $0 }' "$WORK/stopping"). The release has no dry run of this commit"
  fi
  { echo "$(date '+%Y-%m-%d %H:%M') for $TAG"; sed 's/^/red, reported: /' "$WORK/reported"; sed 's/^/not run: /' "$WORK/skipped"; } > "$WORK/mac-tests.txt" \
    || stop "cannot write the record of the tests"
}

# find_tag: sets TAG: the tag release-* that GitHub has on COMMIT; else release-<today>, else the next free release-<today>-N.
# The tag of another commit is no name for this one.
find_tag() {
  limited "$CALL_LIMIT" git -C "$TOP" ls-remote --tags "$REMOTE" 'refs/tags/release-*' > "$WORK/refs" 2> "$WORK/refs.err" < /dev/null \
    || stop_with "$WORK/refs.err" "cannot read the tags of $REPO on GitHub"
  # An annotated tag names a tag object; its peeled line, ^{}, is the commit.
  awk '{ name = $2; sub(/^refs\/tags\//, "", name); if (sub(/\^\{\}$/, "", name)) peeled[name] = $1; else plain[name] = $1 }
       END { for (n in plain) print n " " ((n in peeled) ? peeled[n] : plain[n]) }' "$WORK/refs" > "$WORK/there"
  names=$(awk -v c="$COMMIT" '$2 == c { print $1 }' "$WORK/there" | sort -u)
  case "$names" in
    *"
"*) stop "more than one tag release-* is on the commit $COMMIT on GitHub: $(printf '%s\n' "$names" | tr '\n' ' '): one release has one tag" ;;
  esac
  TAG=$names
  if [ -n "$TAG" ]; then
    echo "   the release's name: $TAG, the tag GitHub has on this commit already"
    return 0
  fi
  day=release-$(date +%Y-%m-%d)
  TAG=$day n=1
  while awk -v t="$TAG" '$1 == t { found = 1 } END { exit !found }' "$WORK/there"; do
    n=$((n + 1))
    TAG=$day-$n
  done
  echo "   the release's name: $TAG (GitHub has no tag of it)"
}

# -- the run ----------------------------------------------------------------------------------------------------------------
dry_run() {
  trap 'stop "interrupted"' HUP INT TERM
  WORK=$(mktemp -d "$LOGS/work.XXXXXX") || stop "cannot make a directory in $LOGS"
  TEST_CLONE='' TEST_TMP=''
  trap at_end EXIT
  RC=1

  # -- 1. the commit ---------------------------------------------------------------------------------------------------------
  step 1 "the commit"
  COMMIT=$(git -C "$TOP" rev-parse --verify --quiet 'HEAD^{commit}' 2> /dev/null) || stop "$TOP has no commit"
  [ "${#COMMIT}" = 40 ] || stop "cannot read the commit of $TOP"
  [ -z "${GITHUB_SHA:-}" ] || [ "$GITHUB_SHA" = "$COMMIT" ] || stop "the checkout is at $COMMIT, and the run is for $GITHUB_SHA"
  SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
  echo "   $COMMIT"
  git -C "$TOP" status --porcelain --untracked-files=no > "$WORK/status" 2>&1 || stop_with "$WORK/status" "git status failed in $TOP"
  [ ! -s "$WORK/status" ] || stop_with "$WORK/status" "the tree $TOP has changed files (above): the dry run builds a commit as it is"
  [ -n "$REPO" ] || REPO=${GITHUB_REPOSITORY:-}
  repo_value
  REMOTE=https://github.com/$REPO
  team_value
  holder_profile_value
  done_step "the commit is $SHORT of $REPO"

  # -- 2. the release's name -------------------------------------------------------------------------------------------------
  step 2 "the release's name, which the Mac archive carries"
  find_tag
  tag_value
  done_step "the release is $TAG"

  # -- 3. the compile --------------------------------------------------------------------------------------------------------
  step 3 "this Mac compiles what only a Mac compiles"
  for name in fetch test package maturin wheel; do rm -f "$ARCHIVES/${TAG:?}/mac-compile/log/$name.rc"; done
  build_mac --compile-only || {
    compile_failed
    stop "this Mac did not compile the commit: the lines above say what and where. The release has no dry run of it"
  }
  done_step "this Mac compiled it"

  # -- 4. the Mac's tests ----------------------------------------------------------------------------------------------------
  step 4 "this Mac runs the tests it can run with nobody (they take a while)"
  mac_tests
  if [ -s "$WORK/reported" ]; then done_step "done, with red tests reported (above)"; else done_step "green"; fi

  # -- 5. the archive and the wheel ------------------------------------------------------------------------------------------
  step 5 "the archive and the wheel of $TAG, unsigned, built once"
  rm -rf "${ARCHIVES:?}/$TAG/mac-dry-run"
  build_mac --dry-run || stop "build-mac.sh --dry-run did not make the archive and the wheel: $ARCHIVES/$TAG/mac-dry-run/log has what it printed"
  BUILT=$ARCHIVES/$TAG/mac-dry-run
  done_step "built"

  # -- 6. the artifact's content ---------------------------------------------------------------------------------------------
  step 6 "the artifact: the archive, the wheel, SHA256SUMS and the record of the tests"
  NAME=procession-$SHORT-arm64-darwin
  ls -A "$BUILT/out" > "$WORK/listing" || stop "cannot list $BUILT/out"
  [ "$(cat "$WORK/listing")" = "SHA256SUMS
$NAME.tar.gz" ] || stop_with "$WORK/listing" "$BUILT/out does not hold exactly SHA256SUMS and $NAME.tar.gz"
  ls -A "$BUILT/wheel" > "$WORK/listing" || stop "cannot list $BUILT/wheel"
  WHEEL=$(sed -n "s/^\(p_ermit-[0-9.]*+g$SHORT-cp312-abi3-macosx_[0-9_]*_arm64\.whl\)\$/\1/p" "$WORK/listing")
  [ -n "$WHEEL" ] && [ "$(cat "$WORK/listing")" = "SHA256SUMS
$WHEEL" ] || stop_with "$WORK/listing" "$BUILT/wheel does not hold exactly SHA256SUMS and the arm64 wheel of $COMMIT"
  cp "$BUILT/out/$NAME.tar.gz" "$BUILT/wheel/$WHEEL" "$OUT/" || stop "cannot copy the archive and the wheel into $OUT"
  # One SHA256SUMS of exactly the two lines, as for the Linux files.
  ( cd "$OUT" && shasum -a 256 "$NAME.tar.gz" "$WHEEL" > SHA256SUMS ) || stop "cannot write SHA256SUMS"
  cp "$WORK/mac-tests.txt" "$OUT/mac-tests.txt" || stop "cannot write mac-tests.txt in $OUT"
  ( cd "$OUT" && shasum -a 256 -c SHA256SUMS ) > "$WORK/check" 2>&1 || stop_with "$WORK/check" "the files of $OUT are not the ones its SHA256SUMS names"
  [ "$(awk 'END { print NR }' "$OUT/SHA256SUMS")" = 2 ] || stop "SHA256SUMS has not exactly two lines"
  tar -xOzf "$OUT/$NAME.tar.gz" "$NAME/BUILD-INFO" > "$WORK/build-info" 2> "$WORK/build-info.err" \
    || stop_with "$WORK/build-info.err" "BUILD-INFO cannot be read from $NAME.tar.gz"
  grep -qxF "commit: $COMMIT" "$WORK/build-info" || stop "BUILD-INFO of $NAME.tar.gz does not name the commit $COMMIT"
  grep -qxF "release: $TAG" "$WORK/build-info" || stop "BUILD-INFO of $NAME.tar.gz does not say \"release: $TAG\": the name is not the one baked in"
  LEFT="$OUT holds the files of this run; the run is red and nothing of it is to be used"
  echo "   $NAME.tar.gz and $WHEEL, digests checked; BUILD-INFO: commit $COMMIT, release $TAG"
  sed 's/^/procession-sha256sums: /' "$OUT/SHA256SUMS"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
      echo "## arm64 Mac, built once, unsigned: the release $TAG of $SHORT"
      echo
      echo '```'
      cat "$OUT/SHA256SUMS"
      echo '```'
      if grep -q '^red, reported: ' "$OUT/mac-tests.txt"; then
        echo
        echo "### Red tests: reported, and they did not stop this run"
        echo
        echo '```'
        sed -n 's/^red, reported: //p' "$OUT/mac-tests.txt"
        echo '```'
      fi
      if grep -q '^not run: ' "$OUT/mac-tests.txt"; then
        echo
        echo "### Not run on this Mac"
        echo
        echo '```'
        sed -n 's/^not run: //p' "$OUT/mac-tests.txt"
        echo '```'
      fi
    } >> "$GITHUB_STEP_SUMMARY" || echo "   the summary of the run could not be written"
  fi
  done_step "$OUT is complete"
  echo
  echo "the dry run's Mac half is done: release $TAG of $SHORT. ci/package/release.sh signs and publishes these files as they are."
}

# One log of everything. The shell around the run catches the signals and goes on, so that the log's path is the last line
# also of a run that was interrupted; tee -i lives through them.
trap : HUP INT TERM
{
  trap : HUP INT TERM
  ( dry_run ) < /dev/null
  echo "$?" > "$LOG.rc"
} 2>&1 | tee -i -a "$LOG"
code=$(cat "$LOG.rc" 2> /dev/null)
rm -f "$LOG.rc"
echo "log: $LOG"
exit "${code:-1}"
