#!/bin/sh
# The operator's way from the candidate to the published release, as one command. On the operator's Mac, in Terminal of
# their own account, in the root of the checkout of procession, after gastown/sync --apply brought agent/main there:
#   git switch --detach agent/main && sh ci/package/release.sh
# (sync moves agent/main and no working tree; the first command makes this script the candidate's own.) It takes no value:
# the candidate is the checkout's agent/main, the repository the one the checkout's remote names (mac-values.sh), the tag
# release-<today>. In this order; whatever fails is a STOP, with a line NOT DONE, and nothing is pushed after one:
#   1. the candidate and the tag's name. A STOP where tracked files are changed, where this script and its helpers are not
#      the candidate's, and where main here or on GitHub cannot move forward to it
#   2. before anything is pushed: this Mac compiles what the build of the Mac archive compiles (build-mac.sh --compile-only:
#      the test programs, package.sh with the apps, the key holder and preserve with its engine, the wheel), from a clone in
#      ~/procession-archives. A failure shows the compiler's errors with file and line
#   3. before anything is pushed: this Mac runs every test it can run with nobody, in a clone of the candidate that builds
#      into step 2's build tree. First cargo fetch --locked, then each step that the candidate's
#      `sh ci/sweep/sweep.sh --test-steps` names, as `--step NAME` runs it (that script's head), each ended after TEST_LIMIT.
#      They are: the Swift tests of the key holder and its dialog, the workspace tests (with the key holder's fake built and
#      required), preserve's engine tests, the front ends' checks, the tests of build-mac.sh and sign-mac.sh, of this
#      script, of the package's scripts, of ci/linux, ci/sweep and the clock check, and every flow test of a hand script.
#      They get nothing on their input, a temporary directory of their own, no ssh agent of the account and no signing of
#      commits or tags. All steps run. A red step stops the release (a STOP that names the failing tests and their log, and
#      nothing is pushed) only where the gate's list names it: ci/package/release-gate.list, one line for each property of
#      the release path itself (release-script-test, package-mac-tests, package-scripts-tests, clock-test). Every other red
#      step or test is REPORTED: printed with the failing tests and the log under a head line that says it does not stop the
#      release (the operator's decision of 2026-12-16, doc/adr/a-red-test-stops-a-step-only-where-it-protects-a-confirmed-
#      durable-property.md), kept in a file beside the run's log, listed again before the question of step 6 and in the
#      last lines of the run, and the run goes on. A step or a test that says SKIPPED did not run: it is listed here and
#      again before the question
#   4. main moves forward to the candidate and is pushed
#   5. the dry run: .github/workflows/release.yml by hand on main, found and waited for. It is the release's only build: it
#      builds, tests and attests the Linux archive and the wheel and keeps them as an artifact (7 days). Red or cancelled: a
#      STOP with the run's address and the failed job and step; before it the end of that log, kept whole beside this run's
#      log, or, where the log cannot be had, the commands that fetch it. A green dry run of the commit counts only while its
#      artifact is there and is of the commit; otherwise a new one is started
#   6. one question, answered by typing the tag's name. Only then:
#   7. the tag is made and pushed, its run waited for (it builds nothing: it takes the artifact of the green dry run of that
#      commit, verifies its attestation and publishes it), the release's three assets checked; the digest and the address of
#      the Linux archive and the dry run they come from are printed for the mayor
#   8. the checkout is left on main at the release, so that sh ci/package/build-mac.sh runs as it stands
# No test runs on the Mac for the first time after the tag: build-mac.sh builds the archive there and does not run step 3's
# tests again, which it knows by step 3's record (it names the red tests that were reported). Only the hand session (ci/hand-test/session.sh) runs what needs a person,
# a signature of the developer identity or the installed package, and, with the full sweep, the lints and source checks.
# How long step 3 takes is NOT measured on a Mac; its line in the log, "step 3: ... (N min M s)", says it.
# A second run goes on where the first stopped: each step first looks at what is there and says "already" for it. A tag
# that is on the candidate is the release's, whatever its day. Where release-<today> is on another commit, the name is the
# next free release-<today>-N.
#
# No call of gh, and none of git to GitHub, waits without a limit (limited, READ_LIMIT and those beside it). A read that
# fails or ends at its limit while a run or its release is waited for is asked again, with a line that says so.
#
# A tag that is pushed publishes a release and is not taken back. So the tag is pushed only after a green dry run of the
# same commit and the typed name, and the compile and the tests of steps 2 and 3 come before anything is pushed. What the
# tag publishes is what that dry run built, bit for bit (a release is built once and promoted, the operator's direction of
# 2026-12-21): the tag's run has no build.
#
# It writes: one log in ~/procession-archives/release-logs, whose path is the last line; beside it the failed log of a red
# run, where it can be had; ~/procession-archives/before-tag/
# <commit> once step 2 passed (a later run does not compile that commit again) and <commit>-tests once step 3 ended without
# a STOP, green or with red tests reported, which its lines `red, reported: ...` name (a later run, and build-mac.sh after the
# tag, do not run them again for that commit; to run them again, remove that file); the logs of step 3 in a directory beside
# this run's log, and beside it, where a step was red and reported, the file <log>-red.txt with the lines as printed; its clone in ~/procession-archives/<tag>/mac-test and
# a temporary directory /tmp/rt.XXXXXX, both removed when the run ends; what build-mac.sh --compile-only writes
# (~/procession-archives/<tag>/mac-compile and the build tree ~/procession-archives/<tag>/target, which build-mac.sh then
# uses); in the checkout main, the tag and, in step 8, the branch checked out. Every step's line carries the time it took.
# It refuses in an agent session (CLAUDECODE is set).
#
# Exit code: 0 the release is published and the checkout ready; 1 a step stopped; 2 it could not start.
set -u
umask 022
# The build keeps the locale this was started with; what this script itself reads of a tool's output is in C.
unset START_LC_ALL CDPATH
if [ "${LC_ALL+set}" = set ]; then START_LC_ALL=$LC_ALL; fi
LC_ALL=C
export LC_ALL

WORKFLOW=.github/workflows/release.yml
# How often GitHub is asked, in seconds, and how often at most: a run has 120 minutes and its publishing 15.
RUN_PAUSE=30
RUN_POLLS=360
# A run that was just started, until GitHub lists it.
FIND_PAUSE=5
FIND_POLLS=60
# How long one call may take, in seconds: gh's reads of a run, its jobs and a release; then the failed log, git's reads
# (the account's key may ask for a passphrase or a touch), the start of the dry run and the download; then a push.
READ_LIMIT=30
CALL_LIMIT=60
PUSH_LIMIT=300
# How long cargo fetch and each step of the Mac's tests may take, in seconds.
TEST_LIMIT=3600
XCODE_APP=/Applications/Xcode.app/Contents/Developer

LEFT="nothing was pushed or tagged"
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
usage, on the Mac, in the root of the checkout of procession, after gastown/sync --apply:
  git switch --detach agent/main && sh ci/package/release.sh
It takes no value. It compiles on this Mac what only a Mac compiles, runs the tests this Mac can run with nobody, moves
main to agent/main and pushes it, runs the release workflow as a dry run (the one build), asks once for the tag's name,
pushes the tag, waits for the tag's run, which only publishes the dry run's archive, and prints what the mayor needs, with
the dry run it came from. A red test stops it only where ci/package/release-gate.list names
its step; every other red test is reported and the run goes on. A second run goes on where the first stopped.
USAGE
}

case "${1:-}" in
  '') ;;
  -h|--help) usage; exit 0 ;;
  *) stop "this script takes no argument (sh ci/package/release.sh --help)" ;;
esac
# -- preconditions (nothing written yet) -------------------------------------------------------------------------------------
[ -z "${CLAUDECODE:-}" ] || stop "this is an agent session (CLAUDECODE is set): a release is the operator's, in their own terminal"
[ "$(uname -s)" = Darwin ] || stop "this is no Mac"
[ "$(uname -m)" = arm64 ] || stop "this Mac is not arm64, and the archive is for arm64"
[ "$(id -u)" != 0 ] || stop "run this in your own account, not as root"
GH=$(command -v gh) || stop "gh (the GitHub CLI) is not on the PATH"
case "$GH" in /*) ;; *) stop "$GH is not a program on the PATH" ;; esac
# build-mac.sh looks cargo and rustc up on the PATH this was started with.
START_PATH=$PATH
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
for tool in git tee date sed grep awk cut tail head tr cat sort mkdir mktemp mv rm cp env dirname sleep perl ps; do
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

ARCHIVES=$HOME/procession-archives
LOGS=$ARCHIVES/release-logs
mkdir -p "$LOGS" || stop "cannot make $LOGS"
LOG=$LOGS/release-$(date +%Y%m%d-%H%M%S)-$$.log
: > "$LOG" || stop "cannot write $LOG"

# spent SINCE: the time since then, in words.
spent() {
  s=$(($(date +%s) - $1))
  if [ "$s" -lt 60 ]; then echo "$s s"; else echo "$((s / 60)) min $((s % 60)) s"; fi
}
# step N WORDS, then done_step WORDS: the line of a step, with the time it took.
step() { STEP=$1; STEP_AT=$(date +%s); echo "== $1. $2"; }
done_step() {
  line="step $STEP: $1 ($(spent "$STEP_AT"))"
  echo "   $line"
  echo "$line" >> "$WORK/steps"
  STEP=''
}
# at_end: of every end of a run: the steps with their times.
at_end() {
  if [ -n "$STEP" ]; then
    line="step $STEP: stopped ($(spent "$STEP_AT"))"
    echo "$line" >> "$WORK/steps"
  fi
  if [ -s "$WORK/steps" ]; then
    echo "the steps of this run:"
    sed 's/^/   /' "$WORK/steps"
  fi
  [ -z "$TEST_CLONE" ] || rm -rf "${TEST_CLONE:?}"
  [ -z "$TEST_TMP" ] || rm -rf "${TEST_TMP:?}"
  rm -rf "${WORK:?}"
}

# limited SECONDS COMMAND...: COMMAND; where it has not ended after SECONDS, it and all it started are ended, a line on
# stderr says so and the exit code is 124. macOS has no timeout command, and gh, a Go program, need not end at an alarm set
# before an exec: perl stays its parent. COMMAND stays in this script's process group, so that a question of ssh for a
# passphrase reaches the terminal and Ctrl-C reaches COMMAND.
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

# why FILE: the last line a failed call left there.
why() { grep . "$1" 2> /dev/null | tail -n 1; }

# commit_of REF: sets FOUND to the commit REF names here; returns 1 if it names none.
commit_of() { FOUND=$(git -C "$TOP" rev-parse --verify --quiet "$1^{commit}" 2> /dev/null); }
# is_behind A B: whether the commit A is here and B holds it.
is_behind() { git -C "$TOP" merge-base --is-ancestor "$1" "$2" 2> /dev/null; }

# remote_main: sets GH_MAIN to GitHub's main, empty if it has none.
remote_main() {
  limited "$CALL_LIMIT" git -C "$TOP" ls-remote "$REMOTE" refs/heads/main > "$WORK/main" 2> "$WORK/main.err" < /dev/null \
    || stop_with "$WORK/main.err" "cannot read main of $REPO on GitHub"
  GH_MAIN=$(awk '$2 == "refs/heads/main" { print $1 }' "$WORK/main")
}

# tags: $WORK/here and $WORK/there: "name commit" for each tag release-* here and on GitHub.
tags() {
  git -C "$TOP" for-each-ref 'refs/tags/release-*' --format='%(refname:strip=2) %(objectname) %(*objectname)' > "$WORK/refs" \
    || stop "git cannot list the tags of $TOP"
  # An annotated tag names a tag object; the third word is then the commit.
  awk '{ print $1 " " (NF > 2 ? $3 : $2) }' "$WORK/refs" > "$WORK/here"
  limited "$CALL_LIMIT" git -C "$TOP" ls-remote --tags "$REMOTE" 'refs/tags/release-*' > "$WORK/refs" 2> "$WORK/refs.err" < /dev/null \
    || stop_with "$WORK/refs.err" "cannot read the tags of $REPO on GitHub"
  awk '{ name = $2; sub(/^refs\/tags\//, "", name); if (sub(/\^\{\}$/, "", name)) peeled[name] = $1; else plain[name] = $1 }
       END { for (n in plain) print n " " ((n in peeled) ? peeled[n] : plain[n]) }' "$WORK/refs" > "$WORK/there"
}

# find_tag: sets TAG to the release's name for COMMIT, and TAG_HERE and TAG_THERE to 1 where that tag is on COMMIT already.
find_tag() {
  tags
  names=$(cat "$WORK/here" "$WORK/there" | awk -v c="$COMMIT" '$2 == c { print $1 }' | sort -u)
  case "$names" in
    *"
"*) stop "more than one tag release-* is on the commit $COMMIT: $(printf '%s\n' "$names" | tr '\n' ' '): one release has one tag" ;;
  esac
  TAG=$names TAG_HERE=0 TAG_THERE=0
  if [ -n "$TAG" ]; then
    # The same name on another commit, here or there, is not this release.
    other=$(cat "$WORK/here" "$WORK/there" | awk -v t="$TAG" -v c="$COMMIT" '$1 == t && $2 != c { print $2 }' | sort -u | tr '\n' ' ')
    [ -z "$other" ] || stop "the tag $TAG is the commit $COMMIT in one place and $other in another (here and on GitHub)"
    ! grep -qxF "$TAG $COMMIT" "$WORK/here" || TAG_HERE=1
    ! grep -qxF "$TAG $COMMIT" "$WORK/there" || TAG_THERE=1
    return 0
  fi
  day=release-$(date +%Y-%m-%d)
  TAG=$day n=1
  while cat "$WORK/here" "$WORK/there" | awk -v t="$TAG" '$1 == t { found = 1 } END { exit !found }'; do
    n=$((n + 1))
    TAG=$day-$n
  done
}

# runs EVENT: the runs of the workflow for COMMIT that EVENT started, newest first, into $WORK/runs, a line each:
# id, status, conclusion, branch or tag, address, with tabs between.
runs() {
  limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/workflows/release.yml/runs?head_sha=$COMMIT&event=$1&per_page=100" \
    --jq ".workflow_runs[] | select(.head_sha == \"$COMMIT\") | [.id, .status, (.conclusion // \"-\"), .head_branch, .html_url] | @tsv" \
    > "$WORK/runs" 2> "$WORK/runs.err" < /dev/null
}
list_runs() { runs "$1" || stop_with "$WORK/runs.err" "cannot read the runs of $WORKFLOW in $REPO"; }

# dry_artifact ID: whether the dry run ID still has its artifact x86_64-linux of COMMIT (kept 7 days): what the tag's run
# publishes. A dry run without it is no dry run for the tag.
dry_artifact() {
  limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/runs/$1/artifacts?per_page=100" \
    --jq "[.artifacts[] | select(.name == \"x86_64-linux\" and .expired == false and .workflow_run.head_sha == \"$COMMIT\")] | length" \
    > "$WORK/artifact" 2> "$WORK/artifact.err" < /dev/null || stop_with "$WORK/artifact.err" "cannot read the artifacts of the dry run $1"
  [ "$(cat "$WORK/artifact")" = 1 ]
}

# wait_run ID: until the run has ended; sets RUN_CONCLUSION and RUN_URL.
wait_run() {
  said='' polls=0 unread=0 RUN_URL="https://github.com/$REPO/actions/runs/$1"
  waited=$(date +%s)
  while :; do
    if limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/runs/$1" --jq '[.status, (.conclusion // "-"), .html_url] | @tsv' \
      > "$WORK/run" 2> "$WORK/run.err" < /dev/null; then
      unread=0
      status=$(cut -f 1 "$WORK/run") RUN_CONCLUSION=$(cut -f 2 "$WORK/run") RUN_URL=$(cut -f 3 "$WORK/run")
      if [ "$status" != "$said" ]; then echo "   $(date +%H:%M:%S) the run is $status: $RUN_URL"; said=$status; fi
      [ "$status" != completed ] || return 0
      [ "$status" != waiting ] || stop "the run waits for an approval on GitHub: $RUN_URL"
    else
      unread=$((unread + 1))
      [ "$unread" -lt 20 ] || stop_with "$WORK/run.err" "GitHub did not say $unread times how the run is: $RUN_URL; start this script again"
      echo "   $(date +%H:%M:%S) GitHub did not say how the run is ($(why "$WORK/run.err")); asked again"
    fi
    polls=$((polls + 1))
    [ "$polls" -lt "$RUN_POLLS" ] || stop "the run has not ended after $(spent "$waited"): $RUN_URL; start this script again, it waits for the same run"
    sleep "$RUN_PAUSE"
  done
}

# failed_at ID: sets FAILED_AT, words for a STOP: the jobs of the run that did not succeed, each with its first such step,
# by the run's own fields.
failed_at() {
  tries=1
  until limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/runs/$1/jobs?per_page=100" --jq '
      def red: .conclusion == "failure" or .conclusion == "cancelled" or .conclusion == "timed_out";
      .jobs[] | select(red) | "job " + .name + ([.steps[]? | select(red) | ", step \"" + .name + "\""] | .[0] // "")' \
    > "$WORK/jobs" 2> "$WORK/jobs.err" < /dev/null; do
    if [ "$tries" -ge 3 ]; then
      echo "   which job and step failed could not be read ($(why "$WORK/jobs.err")). This command shows them:"
      echo "       gh run view $1 --repo $REPO"
      FAILED_AT=", failed job and step not read"
      return
    fi
    echo "   $(date +%H:%M:%S) the jobs of the run could not be read ($(why "$WORK/jobs.err")); asked again"
    tries=$((tries + 1))
    sleep "$RUN_PAUSE"
  done
  FAILED_AT=$(awk 'NR > 1 { printf "; " } { printf "%s", $0 }' "$WORK/jobs")
  FAILED_AT=", ${FAILED_AT:-no job of the run is marked as failed}"
}

# red ID: what a run that did not succeed left: its address, the failed job and step (FAILED_AT), and the log of the failed
# steps, whose end is shown and whose whole is kept beside this run's log. The log is asked for once; where it cannot be
# had, the commands that fetch it into that file.
red() {
  echo "   the run: $RUN_URL"
  failed_at "$1"
  kept=${LOG%.log}-run-$1-failed.log
  if limited "$CALL_LIMIT" "$GH" run view "$1" --repo "$REPO" --log-failed > "$WORK/failed" 2> "$WORK/failed.err" < /dev/null \
    && [ -s "$WORK/failed" ]; then
    echo "   the end of the failing job's log:"
    tail -n 60 "$WORK/failed" | sed 's/^/    | /'
    if cp "$WORK/failed" "$kept"; then echo "   the whole of it, to send to the mayor: $kept"; fi
    return
  fi
  said=$(why "$WORK/failed.err")
  echo "   the failing job's log could not be had (${said:-gh printed none}). This command fetches it, into a file for the mayor:"
  echo "       gh run view $1 --repo $REPO --log-failed > '$kept'"
  echo "   and where that prints nothing, the log of every step:"
  echo "       gh run view $1 --repo $REPO --log > '$kept'"
}

# new_run EVENT NOT-THESE [TAG]: waits until GitHub lists a run of EVENT (for TAG, if given) whose id is none of the file
# NOT-THESE; sets RUN_ID, empty if none came.
new_run() {
  polls=0 RUN_ID=''
  while [ "$polls" -lt "$FIND_POLLS" ]; do
    if runs "$1"; then
      RUN_ID=$(awk -F '\t' -v old="$2" -v tag="${3:-}" \
        'BEGIN { while ((getline id < old) > 0) seen[id] = 1 } !($1 in seen) && (tag == "" || $4 == tag) { print $1; exit }' "$WORK/runs")
      [ -z "$RUN_ID" ] || return 0
    else
      echo "   $(date +%H:%M:%S) the runs could not be read ($(why "$WORK/runs.err")); asked again"
    fi
    polls=$((polls + 1))
    sleep "$FIND_PAUSE"
  done
}

# compile: build-mac.sh --compile-only for COMMIT, as this script was started: its PATH and its locale.
compile() {
  if [ "${START_LC_ALL+set}" = set ]; then
    env PATH="$START_PATH" LC_ALL="$START_LC_ALL" sh "$TOP/ci/package/build-mac.sh" "$TAG" --compile-only "$COMMIT"
  else
    env -u LC_ALL PATH="$START_PATH" sh "$TOP/ci/package/build-mac.sh" "$TAG" --compile-only "$COMMIT"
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

# in_clone COMMAND...: COMMAND in the clone for the tests, ended after TEST_LIMIT, with nothing on its input, step 2's build
# tree (TEST_TREE), the PATH and the locale this script was started with and the Xcode build-mac.sh would take. Nothing of
# the account that could put a question on the screen (an ssh agent's key, a signing of commits or tags) or turn the build
# elsewhere reaches it.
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

# gated STEP: whether the gate's list names the sweep step STEP, so that a red STEP stops the release.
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
# the red ones are reported and TESTED is written, with a line `red, reported: ...` for each.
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
    || stop_with "$TEST_LOGS/steps.log" "ci/sweep/sweep.sh of the candidate names no test step"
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
    RED_FILE=${LOG%.log}-red.txt
    { echo "RED, REPORTED, and they do not stop this release (the operator's decision of 2026-12-16; the gate's list is ci/package/release-gate.list):"
      sed 's/^/   /' "$WORK/reported"
    } > "$RED_FILE" || stop "cannot write $RED_FILE"
    cat "$RED_FILE"
    echo "   the same lines: $RED_FILE"
  fi
  if [ -s "$WORK/stopping" ]; then
    stop "the tests of this Mac are red where the gate's list names them: $(awk 'NR > 1 { printf ". " } { printf "%s", $0 }' "$WORK/stopping"). No tag exists for the commit"
  fi
  { echo "$(date '+%Y-%m-%d %H:%M') for $TAG"; echo "logs: $TEST_LOGS"; sed 's/^/red, reported: /' "$WORK/reported"; sed 's/^/not run: /' "$WORK/skipped"; } > "$TESTED.new" \
    && mv "$TESTED.new" "$TESTED" || stop "cannot write $TESTED"
}

# not_run: what the record of the tests lists as skipped.
not_run() {
  grep -q '^not run: ' "$TESTED" 2> /dev/null || return 0
  echo "   NOT run on this Mac, so not shown by these tests:"
  sed -n 's/^not run: /      /p' "$TESTED"
}

# reported_red HEAD: what the record of the tests lists as red and reported, under the line HEAD.
reported_red() {
  grep -q '^red, reported: ' "$TESTED" 2> /dev/null || return 0
  echo "   $1"
  sed -n 's/^red, reported: /      /p' "$TESTED"
}

# -- the run ----------------------------------------------------------------------------------------------------------------
release() {
  trap 'stop "interrupted"' HUP INT TERM
  WORK=$(mktemp -d "$LOGS/work.XXXXXX") || stop "cannot make a directory in $LOGS"
  TEST_CLONE='' TEST_TMP=''
  trap at_end EXIT
  RC=1

  # -- 1. the candidate ------------------------------------------------------------------------------------------------------
  step 1 "the candidate"
  commit_of refs/heads/agent/main || stop "$TOP has no branch agent/main: run gastown/sync --apply first"
  COMMIT=$FOUND
  SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
  echo "   agent/main: $COMMIT"
  echo "   $(git -C "$TOP" log -1 --format='%cd  %s' --date=format:'%Y-%m-%d %H:%M' "$COMMIT")"
  git -C "$TOP" status --porcelain --untracked-files=no > "$WORK/status" 2>&1 || stop_with "$WORK/status" "git status failed in $TOP"
  [ ! -s "$WORK/status" ] || stop_with "$WORK/status" "the tree $TOP has changed files (above): commit or discard them, then start again"
  git -C "$TOP" diff --quiet "$COMMIT" -- ci/package crates/p-ledge/mac/hand-test/found.sh \
    || stop "the scripts of this checkout are not those of agent/main: git switch --detach agent/main && sh ci/package/release.sh"
  commit_of refs/heads/main || stop "$TOP has no branch main"
  MAIN=$FOUND
  is_behind "$MAIN" "$COMMIT" || {
    git -C "$TOP" log --oneline "$COMMIT..$MAIN" > "$WORK/ahead" 2>&1
    stop_with "$WORK/ahead" "main cannot move forward to agent/main: main has the commits above, which agent/main lacks"
  }
  elsewhere=$(git -C "$TOP" worktree list --porcelain \
    | awk -v top="$TOP" '/^worktree / { w = substr($0, 10) } $0 == "branch refs/heads/main" && w != top { print w }')
  [ -z "$elsewhere" ] || stop "main is checked out in another worktree, $elsewhere: it cannot be moved from here"
  REPO=''
  repo_value
  REMOTE=''
  for r in origin $(git -C "$TOP" remote); do
    [ "$(github_name "$(git -C "$TOP" remote get-url "$r" 2> /dev/null)")" = "$REPO" ] || continue
    [ "$(github_name "$(git -C "$TOP" remote get-url --push "$r" 2> /dev/null)")" = "$REPO" ] \
      || stop "the remote $r of $TOP pushes elsewhere than to $REPO"
    REMOTE=$r
    break
  done
  [ -n "$REMOTE" ] || stop "no remote of $TOP names $REPO"
  remote_main
  if [ -n "$GH_MAIN" ] && ! is_behind "$GH_MAIN" "$COMMIT"; then
    stop "main on GitHub is $GH_MAIN, which agent/main does not hold: main cannot move forward to it (gastown/sync --apply says what differs)"
  fi
  find_tag
  if [ "$TAG_THERE" = 1 ]; then
    LEFT="the tag $TAG is on GitHub already; this run pushed no tag"
    echo "   the release's tag: $TAG, on this commit and on GitHub already"
  elif [ "$TAG_HERE" = 1 ]; then
    echo "   the release's tag: $TAG, on this commit here already, not on GitHub"
  else
    echo "   the release's tag: $TAG (not made yet)"
  fi
  tag_value
  done_step "the candidate is $SHORT, the tag $TAG"

  # -- 2. the Mac's compile --------------------------------------------------------------------------------------------------
  step 2 "this Mac compiles what only a Mac compiles, before anything is pushed"
  built=$ARCHIVES/before-tag/$COMMIT
  if [ "$TAG_THERE" = 1 ]; then
    done_step "already past it: the tag is pushed"
  elif [ -f "$built" ]; then
    done_step "already compiled on this Mac, $(cat "$built")"
  else
    echo "   build-mac.sh --compile-only: the apps, the key holder, preserve with its engine and all else the archive builds"
    # What an earlier attempt left must not be read as this one's, where build-mac.sh stops before it clears it.
    for name in fetch test package maturin wheel; do rm -f "$ARCHIVES/${TAG:?}/mac-compile/log/$name.rc"; done
    compile || {
      compile_failed
      stop "this Mac did not compile the candidate: the lines above say what and where. No tag exists for it"
    }
    mkdir -p "$ARCHIVES/before-tag" && echo "$(date '+%Y-%m-%d %H:%M') for $TAG" > "$built" || stop "cannot write $built"
    done_step "this Mac compiled it"
  fi

  # -- 3. the Mac's tests ----------------------------------------------------------------------------------------------------
  step 3 "this Mac runs the tests it can run with nobody, before anything is pushed (they take a while)"
  TESTED=$ARCHIVES/before-tag/$COMMIT-tests
  if [ "$TAG_THERE" = 1 ]; then
    done_step "already past it: the tag is pushed"
  elif [ -f "$TESTED" ]; then
    echo "   known by $TESTED, which is written when this commit's run of the tests ended without a STOP; rm '$TESTED' runs them again"
    not_run
    if grep -q '^red, reported: ' "$TESTED"; then
      reported_red "RED, REPORTED, and they do not stop this release (from the record):"
      done_step "already run on this Mac for this commit, with red tests reported (above), $(head -n 1 "$TESTED")"
    else
      done_step "already green on this Mac for this commit, $(head -n 1 "$TESTED")"
    fi
  else
    mac_tests
    not_run
    if [ -s "$WORK/reported" ]; then done_step "done, with red tests reported (above)"; else done_step "green"; fi
  fi

  # -- 4. main ----------------------------------------------------------------------------------------------------------------
  step 4 "main moves forward to the candidate and is pushed"
  moved=0
  commit_of refs/heads/main || stop "$TOP has no branch main"
  if [ "$FOUND" != "$COMMIT" ]; then
    is_behind "$FOUND" "$COMMIT" || stop "main cannot move forward to $COMMIT"
    if [ "$(git -C "$TOP" symbolic-ref -q --short HEAD)" = main ]; then
      git -C "$TOP" merge --quiet --ff-only "$COMMIT" > "$WORK/merge" 2>&1 < /dev/null || stop_with "$WORK/merge" "main did not move forward"
    else
      git -C "$TOP" update-ref refs/heads/main "$COMMIT" "$FOUND" > "$WORK/merge" 2>&1 || stop_with "$WORK/merge" "main did not move forward"
    fi
    moved=1
    echo "   main: $FOUND -> $COMMIT"
  fi
  remote_main
  if [ "$GH_MAIN" = "$COMMIT" ]; then
    done_step "already: GitHub's main is the candidate$([ "$moved" = 0 ] || echo "; main here moved to it")"
  else
    # Never a tag along with main, whatever the account's git is set to.
    [ "$TAG_THERE" = 1 ] || LEFT="whether main reached GitHub is not known; no tag was pushed. Start this script again, it looks"
    limited "$PUSH_LIMIT" git -C "$TOP" -c push.followTags=false push --no-follow-tags "$REMOTE" refs/heads/main:refs/heads/main > "$WORK/push" 2>&1 < /dev/null \
      || stop_with "$WORK/push" "main was not pushed"
    remote_main
    [ "$GH_MAIN" = "$COMMIT" ] || stop "GitHub's main is ${GH_MAIN:-not there} after the push, not the candidate"
    done_step "main is pushed"
  fi
  [ "$TAG_THERE" = 1 ] || LEFT="main is on GitHub at the candidate; no tag was pushed"

  # -- 5. the dry run ----------------------------------------------------------------------------------------------------------
  step 5 "the dry run of $WORKFLOW on main: it builds, tests and attests what the tag then publishes"
  DRY_URL=''
  if [ "$TAG_THERE" = 1 ]; then
    done_step "already past it: the tag is pushed"
  else
    list_runs workflow_dispatch
    # Only a run on main: the tag's run takes no other.
    green=''
    for id in $(awk -F '\t' '$2 == "completed" && $3 == "success" && $4 == "main" { print $1 }' "$WORK/runs"); do
      if dry_artifact "$id"; then green=$id; break; fi
      echo "   the green dry run $(awk -F '\t' -v i="$id" '$1 == i { print $5 }' "$WORK/runs") has no artifact of this commit any more (kept 7 days): not taken"
    done
    if [ -n "$green" ]; then
      DRY_URL=$(awk -F '\t' -v i="$green" '$1 == i { print $5 }' "$WORK/runs")
      done_step "already green for this commit, with its artifact: $DRY_URL"
    else
      id=$(awk -F '\t' '$2 != "completed" && $4 == "main" { print $1; exit }' "$WORK/runs")
      if [ -n "$id" ]; then
        echo "   a dry run of this commit is there already"
      else
        cut -f 1 "$WORK/runs" > "$WORK/old-runs"
        limited "$CALL_LIMIT" "$GH" workflow run release.yml --repo "$REPO" --ref main > "$WORK/dispatch" 2>&1 < /dev/null \
          || stop_with "$WORK/dispatch" "gh did not say that the dry run started; start this script again, it takes a run that is there"
        new_run workflow_dispatch "$WORK/old-runs"
        id=$RUN_ID
        [ -n "$id" ] || stop "the dry run was started and GitHub lists no run of it for $COMMIT: https://github.com/$REPO/actions; start this script again"
        echo "   started"
      fi
      wait_run "$id"
      if [ "$RUN_CONCLUSION" != success ]; then
        red "$id"
        stop "the dry run ended with $RUN_CONCLUSION$FAILED_AT: $RUN_URL. No tag"
      fi
      dry_artifact "$id" || stop "the dry run is green and holds no artifact x86_64-linux of $COMMIT, which the tag's run publishes: $RUN_URL. No tag"
      DRY_URL=$RUN_URL
      done_step "green, with its artifact: $RUN_URL"
    fi
  fi

  # -- 6. the question ---------------------------------------------------------------------------------------------------------
  step 6 "your word for the tag"
  if [ "$TAG_THERE" = 1 ]; then
    done_step "already past it: the tag is pushed"
  else
    echo "   Next, the tag $TAG on the commit $SHORT is pushed to $REPO on GitHub. That starts $WORKFLOW, whose run"
    echo "   builds nothing: it takes the Linux archive and the wheel of the dry run $DRY_URL,"
    echo "   verifies their attestation and publishes them with SHA256SUMS as the release $TAG."
    echo "   THIS CANNOT BE UNDONE: a pushed tag and its release are not taken back."
    not_run
    reported_red "RED, REPORTED in step 3, and they do not stop this release:"
    # What was typed while the run was waited for is not the answer. On what is no terminal this does nothing.
    perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' 2> /dev/null
    printf '   To go on, type the tag, %s, and press return (anything else stops): ' "$TAG"
    answer=''
    read -r answer || answer=''
    echo
    echo "   answered: $answer"
    [ "$answer" = "$TAG" ] || stop "that was not $TAG: no tag was pushed. Start again when you want to"
    done_step "$TAG was typed"
  fi

  # -- 7. the tag and its release ------------------------------------------------------------------------------------------------
  step 7 "the tag $TAG, its run and its release"
  if [ "$TAG_HERE" = 0 ]; then
    if [ "$TAG_THERE" = 1 ]; then
      limited "$CALL_LIMIT" git -C "$TOP" fetch --quiet --no-tags "$REMOTE" "refs/tags/$TAG:refs/tags/$TAG" > "$WORK/fetch" 2>&1 < /dev/null \
        || stop_with "$WORK/fetch" "cannot fetch the tag $TAG"
    else
      git -C "$TOP" -c tag.gpgSign=false tag "$TAG" "$COMMIT" > "$WORK/tag" 2>&1 < /dev/null || stop_with "$WORK/tag" "the tag $TAG was not made"
    fi
  fi
  commit_of "refs/tags/$TAG" && [ "$FOUND" = "$COMMIT" ] || stop "the tag $TAG here is not on $COMMIT"
  if [ "$TAG_THERE" = 1 ]; then
    echo "   the tag: already on GitHub"
  else
    LEFT="whether the tag $TAG reached GitHub is not known; start this script again, it looks"
    limited "$PUSH_LIMIT" git -C "$TOP" push --no-follow-tags "$REMOTE" "refs/tags/$TAG:refs/tags/$TAG" > "$WORK/push" 2>&1 < /dev/null \
      || stop_with "$WORK/push" "the push of the tag failed; the tag $TAG stays in $TOP"
    echo "   the tag $TAG is pushed"
  fi
  LEFT="the tag $TAG is on GitHub; its release is not checked"
  linux=procession-$SHORT-x86_64-linux.tar.gz
  if released && [ "${RELEASE_STATE%% *}" = false ]; then
    echo "   the release: already published"
  else
    : > "$WORK/no-runs"
    new_run push "$WORK/no-runs" "$TAG"
    [ -n "$RUN_ID" ] || stop "GitHub lists no run of $WORKFLOW for the tag $TAG: https://github.com/$REPO/actions; start this script again"
    wait_run "$RUN_ID"
    if [ "$RUN_CONCLUSION" != success ]; then
      red "$RUN_ID"
      echo "   The tag is pushed and stays. Its run builds nothing and publishes only the archive of a green dry run of $SHORT on"
      echo "   main: where it refused, its first lines say which dry run it took or why none. Without a dry run with its artifact"
      echo "   (kept 7 days), while main is still at $SHORT, start one and wait until it is green:"
      echo "       gh workflow run release.yml --repo $REPO --ref main"
      echo "   Then, once the cause is gone:"
      echo "       gh release view $TAG --repo $REPO          (a draft left behind: gh release delete $TAG --repo $REPO, which asks)"
      echo "       gh run rerun $RUN_ID --repo $REPO --failed"
      echo "   then start this script again. A fault of the commit needs a new commit and a new tag: tell the mayor."
      stop "the tag's run ended with $RUN_CONCLUSION$FAILED_AT: $RUN_URL"
    fi
    tries=1
    until released; do
      [ "$tries" -lt 3 ] || stop_with "$WORK/release.err" "the run is green and $REPO shows no release $TAG"
      echo "   $(date +%H:%M:%S) the release could not be read ($(why "$WORK/release.err")); asked again"
      tries=$((tries + 1))
      sleep "$RUN_PAUSE"
    done
  fi
  # The wheel's version is the tag's own, so its name is read, not made: it must be the one wheel of that commit.
  wheel=$(printf '%s\n' "$RELEASE_STATE" | awk -v commit="+g$SHORT-cp312-abi3-manylinux_2_41_x86_64.whl" \
    '{ for (i = 2; i <= NF; i++) if (index($i, "p_ermit-") == 1 && index($i, commit)) print $i }')
  [ -n "$wheel" ] && [ "$RELEASE_STATE" = "false SHA256SUMS $wheel $linux" ] \
    || stop "the release $TAG is not published with exactly SHA256SUMS, $linux and the wheel of that commit; it says (draft, then the assets): $RELEASE_STATE"
  mkdir "$WORK/fetched" || stop "cannot make $WORK/fetched"
  limited "$CALL_LIMIT" "$GH" release download "$TAG" --repo "$REPO" --pattern SHA256SUMS --dir "$WORK/fetched" > "$WORK/download" 2>&1 < /dev/null \
    || stop_with "$WORK/download" "cannot fetch SHA256SUMS of the release $TAG"
  sum=$(awk -v want="$linux" 'length($1) == 64 && $1 !~ /[^0-9a-f]/ && $0 == $1 "  " want { print }' "$WORK/fetched/SHA256SUMS")
  [ -n "$sum" ] || stop_with "$WORK/fetched/SHA256SUMS" "SHA256SUMS of the release $TAG has no line of $linux"
  if [ -z "$DRY_URL" ] && runs workflow_dispatch; then
    DRY_URL=$(awk -F '\t' '$2 == "completed" && $3 == "success" && $4 == "main" { print $5; exit }' "$WORK/runs")
  fi
  done_step "the release $TAG is published with its three assets"
  echo
  echo "send these to the mayor (a site pins them; they are no secret):"
  echo "$sum"
  echo "https://github.com/$REPO/releases/download/$TAG/$linux"
  echo "built, tested and attested by the dry run ${DRY_URL:-(not found: look at the Actions tab of $REPO)}; the tag's run only published it"
  reported_red "tests that were red and reported in step 3, not stopping this release (send these too):"
  echo

  # -- 8. the checkout ------------------------------------------------------------------------------------------------------------
  LEFT="the release $TAG is published; the checkout is not ready for build-mac.sh"
  step 8 "the checkout, ready for build-mac.sh"
  if [ "$(git -C "$TOP" symbolic-ref -q --short HEAD)" = main ]; then
    was="already: main is checked out"
  else
    git -C "$TOP" switch --quiet main > "$WORK/switch" 2>&1 < /dev/null || stop_with "$WORK/switch" "cannot check out main"
    was="main is checked out"
  fi
  commit_of HEAD && [ "$FOUND" = "$COMMIT" ] || stop "main is not at $COMMIT"
  done_step "$was, at the release's commit"
  echo
  echo "The release $TAG is published. The next command, here, as it stands:"
  echo "    sh ci/package/build-mac.sh"
}

# released: sets RELEASE_STATE to "draft assets..." of the release TAG; returns 1 where gh shows none.
released() {
  RELEASE_STATE=''
  limited "$READ_LIMIT" "$GH" release view "$TAG" --repo "$REPO" --json isDraft,assets --jq '(.isDraft | tostring) + " " + ([.assets[].name] | sort | join(" "))' \
    > "$WORK/release" 2> "$WORK/release.err" < /dev/null || return 1
  RELEASE_STATE=$(cat "$WORK/release")
}

# One log of everything. The shell around the run catches the signals and goes on, so that the log's path is the last line
# also of a run that was interrupted; tee -i lives through them.
trap : HUP INT TERM
{
  trap : HUP INT TERM
  ( release )
  echo "$?" > "$LOG.rc"
} 2>&1 | tee -i -a "$LOG"
code=$(cat "$LOG.rc" 2> /dev/null)
rm -f "$LOG.rc"
# package.sh's make shows the team's id in what it runs; the log, which may be sent on, does not keep it.
team=$(kept_value team)
case "$team" in
  ''|*[!A-Z0-9]*) ;;
  *) sed "s/$team/<team>/g" "$LOG" > "$LOG.new" && mv "$LOG.new" "$LOG" ;;
esac
echo "log: $LOG" | tee -a "$LOG"
exit "${code:-1}"
