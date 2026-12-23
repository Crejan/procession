#!/bin/sh
# The promotion of a release, as one command: the operator's way from the candidate to the published release. A release is
# built once and promoted: the dry run (.github/workflows/release.yml, started by a push of agent/candidate) built, tested
# and attested the Linux archive and wheel on GitHub's own runners and built and tested the unsigned Mac archive and wheel
# on the runner (ci/package/mac-dry-run.sh). This signs the Mac archive of that run, as it is, and publishes everything of that
# run; nothing is built here. On the operator's Mac, in Terminal of their own account, in the root of the checkout of
# procession, after gastown/sync --apply brought agent/candidate there:
#   git switch --detach agent/candidate && sh ci/package/release.sh
# (sync moves refs and no working tree; the first command makes this script the candidate's own. A checkout that descends from
# the candidate does too, where this script's and its helpers' files are those of the candidate.) It takes no value: the
# candidate is the checkout's agent/candidate, the repository the one the checkout's remote names (mac-values.sh), the tag the
# one the dry run baked into the Mac archive. In this order; whatever fails is a STOP, with a line NOT DONE, and nothing is
# pushed or published after one:
#   1. the candidate: agent/candidate here and on GitHub are the same commit; a STOP where tracked files are changed, where this
#      script and its helpers are not the candidate's, and where main here or on GitHub cannot move forward to it. A tag
#      release-* that GitHub has on the candidate already is a release that was pushed: steps 2 to 5 are then past, and
#      step 7 and 8 go on from the record the run of step 4 wrote
#   2. the dry run: the runs of release.yml for that commit on agent/candidate (a push or a dispatch). The newest green one
#      whose jobs build-x86_64-linux and build-arm64-darwin are both green and whose artifacts x86_64-linux and arm64-darwin of the
#      commit are both there (kept 7 days) is taken, and named. Where none is: a run that is not ended is waited for; one that
#      ended red is a STOP with the run's address, the failed job and step and the end of its log; none at all is a STOP with
#      the command for a new dry run. A Mac job that waits for a runner is a STOP with the command that starts the runner
#   3. the Mac archive: the artifact arm64-darwin is downloaded through the REST API and its SHA256 compared with the digest
#      GitHub recorded for it; unpacked, SHA256SUMS checked against the files and against the lines the Mac job printed into
#      its log, BUILD-INFO against the commit; the release's name is the one BUILD-INFO says the archive carries (baked in
#      by the dry run, so the tag the operator types is the one pledge --version names). A name that GitHub or this checkout has
#      on another commit is a STOP: the candidate needs a new dry run. The archive goes to ~/procession-archives/TAG/mac-build/out,
#      the wheel beside it. The reported red tests and what was not run, which the Mac job recorded, are printed
#   4. signing and notarization: sign-mac.sh on that archive, without --publish and before any tag, given the digest the dry
#      run recorded (it signs nothing where the archive's is another). This is where the keychain asks: Allow, never Always
#      Allow, at least once for each of the two identities. Nothing is public yet; a failed notarization stops the release here
#   5. one question, answered by typing the tag's name, after what is to happen and the digests (the artifact's, the unsigned
#      archive's, the package's). Only then:
#   6. main moves forward to the candidate and is pushed
#   7. the tag is made and pushed, its run waited for (it builds nothing: it takes the Linux files of the green dry run of that
#      commit, verifies their attestation and publishes them), the release's three assets checked
#   8. the release mac-unsigned-TAG (the dry run's archive and wheel and their SHA256SUMS) and the release mac-TAG (the package
#      of step 4) are published and read back; the lines for the mayor are printed: the Linux line, the Mac lines, the dry run
# A second run goes on where the first stopped: each step first looks at what is there and says "already" for it. The signed
# package of an earlier run for the same archive is not made again (its record is ~/procession-archives/TAG/mac/signed.record,
# and the package must still have its digest).
#
# No call of gh, and none of git to GitHub, waits without a limit (limited, READ_LIMIT and those beside it). A read that
# fails or ends at its limit while a run or its release is waited for is asked again, with a line that says so.
#
# A tag that is pushed publishes a release and is not taken back. So the tag is pushed only after a green dry run of the
# same commit, a Mac archive whose digest is the one the dry run recorded, its signing and the typed name. What the tag
# publishes is what that dry run built, bit for bit (the operator's direction of 2026-12-21): the tag's run has no build, and
# nothing is built on this Mac.
#
# It writes: one log in ~/procession-archives/release-logs, whose path is the last line; beside it the failed log of a red
# run, where it can be had; ~/procession-archives/TAG/mac-build (the unpacked artifact, with the file .from-artifact), what
# sign-mac.sh writes (~/procession-archives/TAG/mac) and, beside it, promotion.record and, beside the package, signed.record;
# a temporary directory in the log's directory, removed when the run ends; in the checkout main and the tag. Every step's line
# carries the time it took. It refuses in an agent session (CLAUDECODE is set).
#
# Exit code: 0 the release is published; 1 a step stopped; 2 it could not start.
set -u
umask 022
# This script reads the output of tools in C; sign-mac.sh and the rest keep what they set themselves.
LC_ALL=C
export LC_ALL

WORKFLOW=.github/workflows/release.yml
# The branch the dry run is of, its two jobs and its two artifacts (release.yml names the same).
CANDIDATE=agent/candidate
JOB_LINUX=build-x86_64-linux
JOB_MAC=build-arm64-darwin
ART_LINUX=x86_64-linux
ART_MAC=arm64-darwin
# How often GitHub is asked, in seconds, and how often at most: a run has 120 minutes and its publishing 15.
RUN_PAUSE=30
RUN_POLLS=360
# A run that was just started, until GitHub lists it.
FIND_PAUSE=5
FIND_POLLS=60
# How long one call may take, in seconds: gh's reads of a run, its jobs and a release; then the failed log, git's reads
# (the account's key may ask for a passphrase or a touch) and the log of a job; then a push; then the download of the
# artifact and the upload of a release's files.
READ_LIMIT=30
CALL_LIMIT=60
PUSH_LIMIT=300
BULK_LIMIT=900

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
  git switch --detach agent/candidate && sh ci/package/release.sh
It takes no value. It finds the green dry run of agent/candidate (both jobs, both artifacts), takes the Mac archive the dry
run built and checks it against the digest GitHub recorded, signs and notarizes it (the keychain asks), asks once for the
tag's name, moves main to the candidate, pushes the tag, waits for the tag's run, which only publishes the dry run's Linux files,
publishes the Mac archive and the signed package as mac-unsigned-TAG and mac-TAG, and prints what the mayor needs. A second
run goes on where the first stopped.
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
# sign-mac.sh looks gh up on the PATH this was started with.
START_PATH=$PATH
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
for tool in git tee date sed grep awk cut tail head tr cat sort mkdir mktemp mv rm cp cmp env dirname sleep perl ps tar shasum unzip ls; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
case "${HOME:-}" in /*) ;; *) stop "HOME is not set" ;; esac
[ -d "$HOME" ] || stop "HOME is not a directory"
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
[ "$(git -C "$TOP" rev-parse --show-toplevel 2> /dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"
. "$TOP/ci/package/mac-values.sh" || stop "cannot read $TOP/ci/package/mac-values.sh"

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

# remote_branch NAME: sets GH_BRANCH to GitHub's commit of the branch NAME, empty if it has none.
remote_branch() {
  limited "$CALL_LIMIT" git -C "$TOP" ls-remote "$REMOTE" "refs/heads/$1" > "$WORK/branch" 2> "$WORK/branch.err" < /dev/null \
    || stop_with "$WORK/branch.err" "cannot read $1 of $REPO on GitHub"
  GH_BRANCH=$(awk -v r="refs/heads/$1" '$2 == r { print $1 }' "$WORK/branch")
}

# tag_state: sets TAG_HERE and TAG_THERE to 1 where TAG is on COMMIT here, and on GitHub. The same name on another commit,
# anywhere, is a STOP; so is another tag release-* on COMMIT.
tag_state() {
  tags
  other=$(cat "$WORK/here" "$WORK/there" | awk -v t="$TAG" -v c="$COMMIT" '$1 == t && $2 != c { print $2 }' | sort -u | tr '\n' ' ')
  [ -z "$other" ] || stop "the name $TAG, which the dry run baked into the Mac archive, is the commit $other here or on GitHub, not the candidate $COMMIT: the candidate needs a new dry run, which picks another name"
  others=$(cat "$WORK/here" "$WORK/there" | awk -v t="$TAG" -v c="$COMMIT" '$2 == c && $1 != t { print $1 }' | sort -u | tr '\n' ' ')
  [ -z "$others" ] || stop "the candidate $COMMIT has the tag $others, and the dry run's Mac archive carries the name $TAG: one release has one tag"
  TAG_HERE=0 TAG_THERE=0
  ! grep -qxF "$TAG $COMMIT" "$WORK/here" || TAG_HERE=1
  ! grep -qxF "$TAG $COMMIT" "$WORK/there" || TAG_THERE=1
}

# runs EVENT: the runs of the workflow for COMMIT that EVENT started, newest first, into $WORK/runs.EVENT, a line each:
# id, status, conclusion, branch or tag, address, with tabs between.
runs() {
  limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/workflows/release.yml/runs?head_sha=$COMMIT&event=$1&per_page=100" \
    --jq ".workflow_runs[] | select(.head_sha == \"$COMMIT\") | [.id, .status, (.conclusion // \"-\"), .head_branch, .html_url] | @tsv" \
    > "$WORK/runs.$1" 2> "$WORK/runs.err" < /dev/null
}
# dry_runs: the runs of the dry run, a push or a dispatch on the candidate branch, newest first, into $WORK/runs.
dry_runs() {
  for event in push workflow_dispatch; do
    runs "$event" || stop_with "$WORK/runs.err" "cannot read the runs of $WORKFLOW in $REPO"
  done
  cat "$WORK/runs.push" "$WORK/runs.workflow_dispatch" | awk -F '\t' -v b="$CANDIDATE" '$4 == b' | sort -t "$(printf '\t')" -k 1,1nr > "$WORK/runs"
}

# jobs_of ID: the jobs of the run into $WORK/jobs.tsv, a line each: name, status, conclusion, id.
jobs_of() {
  limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/runs/$1/jobs?per_page=100" \
    --jq '.jobs[] | [.name, .status, (.conclusion // "-"), (.id | tostring)] | @tsv' > "$WORK/jobs.tsv" 2> "$WORK/jobs.err" < /dev/null
}

# dry_ready ID: whether the green run ID can be taken: both jobs green, both artifacts of COMMIT there and not expired.
# Sets MAC_JOB (the Mac job's id), MAC_ART (the Mac artifact's id) and MAC_ART_DIGEST (the digest GitHub recorded for it);
# says why not where it cannot.
dry_ready() {
  url=$(awk -F '\t' -v i="$1" '$1 == i { print $5 }' "$WORK/runs")
  jobs_of "$1" || stop_with "$WORK/jobs.err" "cannot read the jobs of the dry run $1"
  for j in "$JOB_LINUX" "$JOB_MAC"; do
    if [ "$(awk -F '\t' -v j="$j" '$1 == j { print $3 }' "$WORK/jobs.tsv")" != success ]; then
      echo "   the dry run $url: its job $j is not green: not taken"
      return 1
    fi
  done
  MAC_JOB=$(awk -F '\t' -v j="$JOB_MAC" '$1 == j { print $4 }' "$WORK/jobs.tsv")
  limited "$READ_LIMIT" "$GH" api "repos/$REPO/actions/runs/$1/artifacts?per_page=100" \
    --jq ".artifacts[] | select(.workflow_run.head_sha == \"$COMMIT\" and .expired == false) | [.name, (.id | tostring), (.digest // \"-\")] | @tsv" \
    > "$WORK/artifacts.tsv" 2> "$WORK/artifacts.err" < /dev/null || stop_with "$WORK/artifacts.err" "cannot read the artifacts of the dry run $1"
  for a in "$ART_LINUX" "$ART_MAC"; do
    if [ "$(awk -F '\t' -v a="$a" '$1 == a' "$WORK/artifacts.tsv" | grep -c .)" != 1 ]; then
      echo "   the dry run $url has no unexpired artifact $a of this commit (kept 7 days): not taken"
      return 1
    fi
  done
  MAC_ART=$(awk -F '\t' -v a="$ART_MAC" '$1 == a { print $2 }' "$WORK/artifacts.tsv")
  MAC_ART_DIGEST=$(awk -F '\t' -v a="$ART_MAC" '$1 == a { print $3 }' "$WORK/artifacts.tsv")
  return 0
}

# mac_waits_for_runner ID: a STOP where the Mac job of the run ID is queued: no runner has taken it.
mac_waits_for_runner() {
  jobs_of "$1" || return 0
  [ "$(awk -F '\t' -v j="$JOB_MAC" '$1 == j { print $2 }' "$WORK/jobs.tsv")" = queued ] || return 0
  echo "   the Mac job of the dry run waits for a runner, and none has taken it. Start the runner on this Mac, in the checkout:"
  echo "       cd '$TOP' && git switch --detach agent/candidate && sh ci/runner/start.sh"
  stop "the Mac job of the dry run is queued: $RUN_URL. Start the runner, then start this script again, it waits for the same run"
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
      mac_waits_for_runner "$1"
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

# new_run NOT-THESE TAG: waits until GitHub lists a run of the push of the tag TAG whose id is none of the file NOT-THESE;
# sets RUN_ID, empty if none came.
new_run() {
  polls=0 RUN_ID=''
  while [ "$polls" -lt "$FIND_POLLS" ]; do
    if runs push; then
      RUN_ID=$(awk -F '\t' -v old="$1" -v tag="$2" \
        'BEGIN { while ((getline id < old) > 0) seen[id] = 1 } !($1 in seen) && $4 == tag { print $1; exit }' "$WORK/runs.push")
      [ -z "$RUN_ID" ] || return 0
    else
      echo "   $(date +%H:%M:%S) the runs could not be read ($(why "$WORK/runs.err")); asked again"
    fi
    polls=$((polls + 1))
    sleep "$FIND_PAUSE"
  done
}

# rec KEY: the rest of the line of KEY in the record of this promotion.
rec() { awk -v k="$1" '$1 == k { sub(/^[^ ]+ /, ""); print; exit }' "$RECORD"; }

# hex FILE: the SHA256 of FILE, 64 characters, or a STOP.
hex() {
  h=$(shasum -a 256 < "$1" | cut -d ' ' -f 1)
  case "$h" in *[!0-9a-f]*) h='' ;; esac
  [ "${#h}" = 64 ] || stop "cannot take the digest of $1"
  printf '%s\n' "$h"
}

# not_run, reported_red HEAD: what the Mac job recorded (mac-tests.txt of the artifact) as skipped, and as red and reported.
not_run() {
  grep -q '^not run: ' "$TESTED" 2> /dev/null || return 0
  echo "   NOT run on the runner's Mac, so not shown by its tests:"
  sed -n 's/^not run: /      /p' "$TESTED"
}
reported_red() {
  grep -q '^red, reported: ' "$TESTED" 2> /dev/null || return 0
  echo "   $1"
  sed -n 's/^red, reported: /      /p' "$TESTED"
}

# mac_release NAME NOTES FILE...: the release NAME with the files, which lie in the current directory: a draft, read back
# and compared with the files, then published. A release of that name that is there already is left as it is: published and
# with exactly these assets, it is "already"; else a STOP (nothing is replaced).
mac_release() {
  rname=$1 rnotes=$2; shift 2
  want=$(printf '%s\n' "$@" | LC_ALL=C sort | tr '\n' ' ')
  if limited "$READ_LIMIT" "$GH" release view "$rname" --repo "$REPO" --json isDraft,assets \
    --jq '(.isDraft | tostring) + " " + ([.assets[].name] | sort | join(" "))' > "$WORK/mac-release" 2> "$WORK/mac-release.err" < /dev/null; then
    [ "$(cat "$WORK/mac-release")" = "false $(printf '%s' "$want" | sed 's/ $//')" ] \
      || stop "$REPO has a release $rname already, and it is not the published one with exactly $want(a draft counts): nothing is replaced; gh release view $rname --repo $REPO"
    echo "   the release $rname: already published"
    return 0
  fi
  LEFT="the tag $TAG is pushed and its Linux release published; $rname is not: a draft may be left (gh release view $rname --repo $REPO, then gh release delete $rname --repo $REPO). Start this script again"
  limited "$BULK_LIMIT" "$GH" release create "$rname" "$@" --repo "$REPO" --draft --target "$COMMIT" --title "$rname" --notes-file "$rnotes" \
    > "$WORK/create" 2>&1 < /dev/null || stop_with "$WORK/create" "the draft of $rname was not made whole"
  rm -rf "${WORK:?}/uploaded"
  mkdir "$WORK/uploaded" || stop "cannot make $WORK/uploaded"
  limited "$BULK_LIMIT" "$GH" release download "$rname" --repo "$REPO" --dir "$WORK/uploaded" > "$WORK/download-back" 2>&1 < /dev/null \
    || stop_with "$WORK/download-back" "cannot fetch back what was uploaded as $rname"
  [ "$(ls -A "$WORK/uploaded" | LC_ALL=C sort | tr '\n' ' ')" = "$want" ] || stop "the draft $rname does not have exactly $want"
  for f in "$@"; do
    cmp -s "$f" "$WORK/uploaded/$f" || stop "$f in the draft $rname is not the file that was uploaded"
  done
  limited "$CALL_LIMIT" "$GH" release edit "$rname" --repo "$REPO" --draft=false > "$WORK/edit" 2>&1 < /dev/null \
    || stop_with "$WORK/edit" "the draft $rname was not published"
  limited "$READ_LIMIT" "$GH" release view "$rname" --repo "$REPO" --json isDraft,url --jq '(.isDraft | tostring) + " " + .url' \
    > "$WORK/view" 2> "$WORK/view.err" < /dev/null || stop_with "$WORK/view.err" "cannot read the release $rname back"
  case "$(cat "$WORK/view")" in "false https://"*) ;; *) stop_with "$WORK/view" "GitHub does not say that $rname is published" ;; esac
  echo "   $rname: $(sed 's/^false //' "$WORK/view")"
}

# -- the run ----------------------------------------------------------------------------------------------------------------
release() {
  trap 'stop "interrupted"' HUP INT TERM
  WORK=$(mktemp -d "$LOGS/work.XXXXXX") || stop "cannot make a directory in $LOGS"
  trap at_end EXIT
  RC=1
  TAG='' RESUME=0

  # -- 1. the candidate ------------------------------------------------------------------------------------------------------
  step 1 "the candidate"
  commit_of "refs/heads/$CANDIDATE" || stop "$TOP has no branch $CANDIDATE: run gastown/sync --apply first"
  COMMIT=$FOUND
  SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
  echo "   $CANDIDATE: $COMMIT"
  echo "   $(git -C "$TOP" log -1 --format='%cd  %s' --date=format:'%Y-%m-%d %H:%M' "$COMMIT")"
  git -C "$TOP" status --porcelain --untracked-files=no > "$WORK/status" 2>&1 || stop_with "$WORK/status" "git status failed in $TOP"
  [ ! -s "$WORK/status" ] || stop_with "$WORK/status" "the tree $TOP has changed files (above): commit or discard them, then start again"
  # HEAD is the candidate, or descends from it with this script's own files as the candidate has them.
  commit_of HEAD || stop "$TOP has no commit"
  [ "$FOUND" = "$COMMIT" ] || is_behind "$COMMIT" "$FOUND" \
    || stop "the checkout is at $FOUND, which does not hold the candidate: git switch --detach $CANDIDATE && sh ci/package/release.sh"
  git -C "$TOP" diff --quiet "$COMMIT" -- ci/package crates/p-ledge/mac/hand-test/found.sh \
    || stop "the scripts of this checkout are not those of $CANDIDATE: git switch --detach $CANDIDATE && sh ci/package/release.sh"
  commit_of refs/heads/main || stop "$TOP has no branch main"
  MAIN=$FOUND
  is_behind "$MAIN" "$COMMIT" || {
    git -C "$TOP" log --oneline "$COMMIT..$MAIN" > "$WORK/ahead" 2>&1
    stop_with "$WORK/ahead" "main cannot move forward to $CANDIDATE: main has the commits above, which $CANDIDATE lacks"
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
  remote_branch "$CANDIDATE"
  [ "$GH_BRANCH" = "$COMMIT" ] \
    || stop "$CANDIDATE on GitHub is ${GH_BRANCH:-not there}, not the candidate of this checkout ($COMMIT): gastown/sync --apply carries it, and the push of it starts the dry run"
  remote_branch main
  GH_MAIN=$GH_BRANCH
  if [ -n "$GH_MAIN" ] && ! is_behind "$GH_MAIN" "$COMMIT"; then
    stop "main on GitHub is $GH_MAIN, which $CANDIDATE does not hold: main cannot move forward to it (gastown/sync --apply says what differs)"
  fi
  # A tag that GitHub has on the candidate is a release that was pushed: it goes on from the record of its promotion.
  tags
  names=$(awk -v c="$COMMIT" '$2 == c { print $1 }' "$WORK/there" | sort -u)
  case "$names" in
    *"
"*) stop "more than one tag release-* is on the commit $COMMIT on GitHub: $(printf '%s\n' "$names" | tr '\n' ' '): one release has one tag" ;;
  esac
  if [ -n "$names" ]; then
    TAG=$names RESUME=1
    tag_value
    RECORD=$ARCHIVES/$TAG/promotion.record
    [ -f "$RECORD" ] \
      || stop "the tag $TAG is on GitHub at the candidate already, and this Mac has no record of its promotion ($RECORD): its Mac files are not known here. Tell the mayor"
    tag_state
    LEFT="the tag $TAG is on GitHub already; this run pushed no tag"
    echo "   the release's tag: $TAG, on this commit and on GitHub already; the record of its promotion: $RECORD"
  fi
  done_step "the candidate is $SHORT${TAG:+, the tag $TAG}"

  if [ "$RESUME" = 1 ]; then
    for n in 2 3 4 5 6; do
      step "$n" "already past it: the tag is pushed"
      done_step "already past it: the tag is pushed"
    done
    TESTED=$ARCHIVES/$TAG/mac-build/mac-tests.txt
    NAME=procession-$SHORT-arm64-darwin
    DRY_URL=$(rec run) ART_DIGEST=$(rec artifact)
    ARCHIVE=$(rec archive) ARCHIVE_DIGEST=$(rec archive_digest) WHEEL=$(rec wheel) WHEEL_DIGEST=$(rec wheel_digest)
    PKG=$(rec package) PKG_DIGEST=$(rec package_digest)
    for v in "$DRY_URL" "$ART_DIGEST" "$ARCHIVE" "$ARCHIVE_DIGEST" "$WHEEL" "$WHEEL_DIGEST" "$PKG" "$PKG_DIGEST"; do
      [ -n "$v" ] || stop "the record $RECORD of the promotion of $TAG is not complete: tell the mayor"
    done
    BUILD=$ARCHIVES/$TAG/mac-build
  else
  # -- 2. the dry run --------------------------------------------------------------------------------------------------------
  step 2 "the dry run of $WORKFLOW on $CANDIDATE: both jobs green, both artifacts there"
  dry_runs
  green=''
  for id in $(awk -F '\t' '$2 == "completed" && $3 == "success" { print $1 }' "$WORK/runs"); do
    if dry_ready "$id"; then green=$id; break; fi
  done
  if [ -z "$green" ]; then
    id=$(awk -F '\t' '$2 != "completed" { print $1; exit }' "$WORK/runs")
    if [ -n "$id" ]; then
      echo "   a dry run of this commit is there, not ended: $(awk -F '\t' -v i="$id" '$1 == i { print $5 }' "$WORK/runs")"
      wait_run "$id"
      if [ "$RUN_CONCLUSION" != success ]; then
        red "$id"
        stop "the dry run ended with $RUN_CONCLUSION$FAILED_AT: $RUN_URL. No tag"
      fi
      dry_ready "$id" || stop "the dry run is green and lacks a job or an artifact that the release needs (above): $RUN_URL. No tag"
      green=$id
    else
      id=$(awk -F '\t' '{ print $1; exit }' "$WORK/runs")
      again="start a new dry run: gh workflow run release.yml --repo $REPO --ref $CANDIDATE (and, for its Mac job, on this Mac: cd '$TOP' && sh ci/runner/start.sh)"
      if [ -n "$id" ]; then
        RUN_URL=$(awk -F '\t' -v i="$id" '$1 == i { print $5 }' "$WORK/runs") RUN_CONCLUSION=$(awk -F '\t' -v i="$id" '$1 == i { print $3 }' "$WORK/runs")
        [ "$RUN_CONCLUSION" != success ] || stop "the newest dry run of $SHORT is green, but it lacks a job or an artifact that the release needs (above): $RUN_URL. No tag; $again"
        red "$id"
        echo "   $again"
        stop "the newest dry run of $SHORT ended with $RUN_CONCLUSION$FAILED_AT: $RUN_URL, and no other is green with its artifacts. No tag"
      fi
      stop "there is no dry run of $SHORT on $CANDIDATE: the push of $CANDIDATE by gastown/sync starts one; or $again"
    fi
  fi
  DRY_URL=$(awk -F '\t' -v i="$green" '$1 == i { print $5 }' "$WORK/runs")
  [ -n "$DRY_URL" ] || DRY_URL=https://github.com/$REPO/actions/runs/$green
  done_step "green, both jobs, both artifacts: $DRY_URL"

  # -- 3. the Mac archive ----------------------------------------------------------------------------------------------------
  step 3 "the Mac archive of the dry run: its digest, its files, its name"
  case "$MAC_ART_DIGEST" in
    sha256:*) ART_DIGEST=${MAC_ART_DIGEST#sha256:} ;;
    *) stop "GitHub records no digest for the artifact $ART_MAC of the dry run (it says: $MAC_ART_DIGEST): the archive cannot be checked, so it is not taken" ;;
  esac
  case "$ART_DIGEST" in *[!0-9a-f]*) ART_DIGEST='' ;; esac
  [ "${#ART_DIGEST}" = 64 ] || stop "the digest GitHub records for the artifact $ART_MAC is not a SHA256: $MAC_ART_DIGEST"
  limited "$BULK_LIMIT" "$GH" api "repos/$REPO/actions/artifacts/$MAC_ART/zip" > "$WORK/artifact.zip" 2> "$WORK/zip.err" < /dev/null \
    || stop_with "$WORK/zip.err" "cannot download the artifact $ART_MAC of the dry run"
  [ "$(hex "$WORK/artifact.zip")" = "$ART_DIGEST" ] \
    || stop "the artifact downloaded has the digest sha256:$(hex "$WORK/artifact.zip"), and GitHub recorded sha256:$ART_DIGEST for it: nothing is taken"
  mkdir "$WORK/unzipped" || stop "cannot make $WORK/unzipped"
  unzip -q "$WORK/artifact.zip" -d "$WORK/unzipped" > "$WORK/unzip.log" 2>&1 < /dev/null || stop_with "$WORK/unzip.log" "cannot unpack the artifact"
  NAME=procession-$SHORT-arm64-darwin
  ARCHIVE=$NAME.tar.gz
  ls -A "$WORK/unzipped" | LC_ALL=C sort > "$WORK/listing"
  WHEEL=$(sed -n "s/^\(p_ermit-[0-9.]*+g$SHORT-cp312-abi3-macosx_[0-9_]*_arm64\.whl\)\$/\1/p" "$WORK/listing")
  [ -n "$WHEEL" ] && [ "$(cat "$WORK/listing")" = "$(printf '%s\n' "$ARCHIVE" "$WHEEL" SHA256SUMS mac-tests.txt | LC_ALL=C sort)" ] \
    || stop_with "$WORK/listing" "the artifact does not hold exactly $ARCHIVE, the arm64 wheel of $COMMIT, SHA256SUMS and mac-tests.txt"
  for f in "$ARCHIVE" "$WHEEL" SHA256SUMS mac-tests.txt; do
    [ -f "$WORK/unzipped/$f" ] && [ ! -L "$WORK/unzipped/$f" ] || stop "$f in the artifact is no plain file"
  done
  awk -v a="$ARCHIVE" -v w="$WHEEL" \
    'length($1) == 64 && $1 !~ /[^0-9a-f]/ { if ($0 == $1 "  " a) x++; if ($0 == $1 "  " w) y++ } END { exit !(NR == 2 && x == 1 && y == 1) }' \
    "$WORK/unzipped/SHA256SUMS" || stop_with "$WORK/unzipped/SHA256SUMS" "SHA256SUMS of the artifact is not the two lines of $ARCHIVE and $WHEEL"
  ( cd "$WORK/unzipped" && shasum -a 256 -c SHA256SUMS ) > "$WORK/digests" 2>&1 \
    || stop_with "$WORK/digests" "the files of the artifact are not the ones its SHA256SUMS names"
  # What the Mac job printed into its log: the lines it made, which nobody could change after it ended.
  limited "$CALL_LIMIT" "$GH" api "repos/$REPO/actions/jobs/$MAC_JOB/logs" > "$WORK/job.log" 2> "$WORK/job-log.err" < /dev/null \
    || stop_with "$WORK/job-log.err" "cannot read the log of the Mac job $MAC_JOB of the dry run, which holds the lines of SHA256SUMS"
  awk '{ sub(/\r$/, ""); m = "procession-sha256sums: "; i = index($0, m); if (i) print substr($0, i + length(m)) }' "$WORK/job.log" \
    | LC_ALL=C sort -u > "$WORK/log-sums"
  LC_ALL=C sort "$WORK/unzipped/SHA256SUMS" > "$WORK/file-sums"
  cmp -s "$WORK/log-sums" "$WORK/file-sums" \
    || stop "the SHA256SUMS of the artifact is not the one the Mac job printed into its log (lines procession-sha256sums: of $DRY_URL): nothing is taken"
  tar -xOzf "$WORK/unzipped/$ARCHIVE" "$NAME/BUILD-INFO" > "$WORK/build-info" 2> "$WORK/build-info.err" \
    || stop_with "$WORK/build-info.err" "BUILD-INFO cannot be read from $ARCHIVE"
  grep -qxF "commit: $COMMIT" "$WORK/build-info" || stop "BUILD-INFO of $ARCHIVE does not name the candidate $COMMIT"
  [ "$(grep -c '^release: ' "$WORK/build-info")" = 1 ] || stop_with "$WORK/build-info" "BUILD-INFO of $ARCHIVE has not exactly one line \"release: ...\""
  TAG=$(sed -n 's/^release: //p' "$WORK/build-info")
  tag_value
  tag_state
  LEFT="nothing was pushed or tagged; the Mac archive is unpacked in $ARCHIVES/$TAG/mac-build"
  ARCHIVE_DIGEST=$(hex "$WORK/unzipped/$ARCHIVE") WHEEL_DIGEST=$(hex "$WORK/unzipped/$WHEEL")
  BUILD=$ARCHIVES/$TAG/mac-build
  if [ -e "$BUILD" ] || [ -L "$BUILD" ]; then
    [ ! -L "$BUILD" ] && [ -f "$BUILD/.from-artifact" ] \
      || stop "$BUILD is there and is not an unpacked artifact of this script (an old build-mac.sh?): move it away, then start again: $(away "$BUILD")"
    rm -rf "${BUILD:?}" || stop "cannot remove $BUILD of an earlier run"
  fi
  mkdir -p "$ARCHIVES/$TAG" && mkdir "$BUILD" "$BUILD/out" "$BUILD/wheel" || stop "cannot make $BUILD"
  chmod 0700 "$BUILD" || stop "cannot set the mode of $BUILD"
  cp "$WORK/unzipped/$ARCHIVE" "$BUILD/out/" && cp "$WORK/unzipped/$WHEEL" "$BUILD/wheel/" \
    && cp "$WORK/unzipped/SHA256SUMS" "$WORK/unzipped/mac-tests.txt" "$BUILD/" \
    && awk -v n="$ARCHIVE" '$2 == n' "$WORK/unzipped/SHA256SUMS" > "$BUILD/out/SHA256SUMS" \
    && awk -v n="$WHEEL" '$2 == n' "$WORK/unzipped/SHA256SUMS" > "$BUILD/wheel/SHA256SUMS" \
    && echo "$ART_DIGEST" > "$BUILD/.from-artifact" || stop "cannot write in $BUILD"
  TESTED=$BUILD/mac-tests.txt
  echo "   the artifact $ART_MAC of $DRY_URL: sha256:$ART_DIGEST, the digest GitHub recorded"
  echo "   $ARCHIVE: sha256:$ARCHIVE_DIGEST; $WHEEL: sha256:$WHEEL_DIGEST"
  echo "   BUILD-INFO: commit $COMMIT, release $TAG; SHA256SUMS is the one the Mac job printed"
  not_run
  reported_red "RED, REPORTED by the Mac job of the dry run, and they do not stop this release:"
  done_step "unpacked in $BUILD, the release is $TAG"

  # -- 4. signing and notarization -------------------------------------------------------------------------------------------
  step 4 "signing and notarizing that archive; the keychain asks (Allow, never Always Allow)"
  PKG=procession-$TAG-arm64.pkg
  PKGDIR=$ARCHIVES/$TAG/mac/release
  SIGNED=$ARCHIVES/$TAG/mac/signed.record
  if [ -f "$SIGNED" ] && [ -f "$PKGDIR/$PKG" ] && grep -qxF "archive $ARCHIVE_DIGEST" "$SIGNED" \
    && grep -qxF "package $(hex "$PKGDIR/$PKG")" "$SIGNED"; then
    PKG_DIGEST=$(hex "$PKGDIR/$PKG")
    done_step "already signed for this archive: $PKGDIR/$PKG, sha256:$PKG_DIGEST"
  else
    LEFT="nothing was pushed or tagged; the signing may have left $ARCHIVES/$TAG/mac (sign-mac.sh says how to move it away)"
    env PATH="$START_PATH" sh "$TOP/ci/package/sign-mac.sh" "$TAG" --repo "$REPO" --commit "$COMMIT" --archive-digest "$ARCHIVE_DIGEST" \
      || stop "sign-mac.sh did not make the package (above): nothing was pushed or published"
    [ -f "$PKGDIR/$PKG" ] && [ ! -L "$PKGDIR/$PKG" ] && [ -f "$PKGDIR/SHA256SUMS" ] || stop "sign-mac.sh left no package $PKGDIR/$PKG with its SHA256SUMS"
    PKG_DIGEST=$(hex "$PKGDIR/$PKG")
    [ "$(cat "$PKGDIR/SHA256SUMS")" = "$PKG_DIGEST  $PKG" ] || stop "$PKGDIR/SHA256SUMS is not the one line of $PKG"
    printf 'archive %s\npackage %s\n' "$ARCHIVE_DIGEST" "$PKG_DIGEST" > "$SIGNED" || stop "cannot write $SIGNED"
    done_step "signed and notarized: $PKGDIR/$PKG, sha256:$PKG_DIGEST"
  fi
  RECORD=$ARCHIVES/$TAG/promotion.record
  {
    echo "commit $COMMIT"
    echo "run $DRY_URL"
    echo "artifact $ART_DIGEST"
    echo "archive $ARCHIVE"
    echo "archive_digest $ARCHIVE_DIGEST"
    echo "wheel $WHEEL"
    echo "wheel_digest $WHEEL_DIGEST"
    echo "package $PKG"
    echo "package_digest $PKG_DIGEST"
  } > "$RECORD.new" && mv "$RECORD.new" "$RECORD" || stop "cannot write $RECORD"

  # -- 5. the question -------------------------------------------------------------------------------------------------------
  step 5 "your word for the tag"
  echo "   Next, main moves to the commit $SHORT and the tag $TAG on it is pushed to $REPO on GitHub. That starts $WORKFLOW, whose"
  echo "   run builds nothing: it takes the Linux archive and the wheel of the dry run $DRY_URL,"
  echo "   verifies their attestation and publishes them with SHA256SUMS as the release $TAG. Then the Mac archive of that dry run"
  echo "   and the package signed just now are published as mac-unsigned-$TAG and mac-$TAG:"
  echo "      the artifact          sha256:$ART_DIGEST"
  echo "      the unsigned archive  sha256:$ARCHIVE_DIGEST"
  echo "      the package           sha256:$PKG_DIGEST"
  echo "   THIS CANNOT BE UNDONE: a pushed tag and its release are not taken back."
  not_run
  reported_red "RED, REPORTED by the Mac job of the dry run, and they do not stop this release:"
  # What was typed while the run was waited for is not the answer. On what is no terminal this does nothing.
  perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' 2> /dev/null
  printf '   To go on, type the tag, %s, and press return (anything else stops): ' "$TAG"
  answer=''
  read -r answer || answer=''
  echo
  echo "   answered: $answer"
  [ "$answer" = "$TAG" ] || stop "that was not $TAG: no tag was pushed. Start again when you want to (the signed package is kept)"
  done_step "$TAG was typed"
  fi

  # -- 6. main ---------------------------------------------------------------------------------------------------------------
  step 6 "main moves forward to the candidate and is pushed"
  if [ "$TAG_THERE" = 1 ]; then
    done_step "already past it: the tag is pushed"
  else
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
    remote_branch main
    if [ "$GH_BRANCH" = "$COMMIT" ]; then
      done_step "already: GitHub's main is the candidate$([ "$moved" = 0 ] || echo "; main here moved to it")"
    else
      LEFT="whether main reached GitHub is not known; no tag was pushed. Start this script again, it looks"
      # Never a tag along with main, whatever the account's git is set to.
      limited "$PUSH_LIMIT" git -C "$TOP" -c push.followTags=false push --no-follow-tags "$REMOTE" refs/heads/main:refs/heads/main > "$WORK/push" 2>&1 < /dev/null \
        || stop_with "$WORK/push" "main was not pushed"
      remote_branch main
      [ "$GH_BRANCH" = "$COMMIT" ] || stop "GitHub's main is ${GH_BRANCH:-not there} after the push, not the candidate"
      done_step "main is pushed"
    fi
    LEFT="main is on GitHub at the candidate; no tag was pushed"
  fi

  # -- 7. the tag and the Linux release ----------------------------------------------------------------------------------------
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
    new_run "$WORK/no-runs" "$TAG"
    [ -n "$RUN_ID" ] || stop "GitHub lists no run of $WORKFLOW for the tag $TAG: https://github.com/$REPO/actions; start this script again"
    wait_run "$RUN_ID"
    if [ "$RUN_CONCLUSION" != success ]; then
      red "$RUN_ID"
      echo "   The tag is pushed and stays. Its run builds nothing and publishes only the Linux files of a green dry run of $SHORT on"
      echo "   $CANDIDATE: where it refused, its first lines say which dry run it took or why none. Without a dry run with its artifacts"
      echo "   (kept 7 days), start one and wait until it is green:"
      echo "       gh workflow run release.yml --repo $REPO --ref $CANDIDATE"
      echo "   Then, once the cause is gone:"
      echo "       gh release view $TAG --repo $REPO          (a draft left behind: gh release delete $TAG --repo $REPO, which asks)"
      echo "       gh run rerun $RUN_ID --repo $REPO --failed"
      echo "   then start this script again, which goes on with the Mac's two releases. A fault of the commit needs a new commit and a"
      echo "   new tag: tell the mayor."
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
  lwheel=$(printf '%s\n' "$RELEASE_STATE" | awk -v commit="+g$SHORT-cp312-abi3-manylinux_2_41_x86_64.whl" \
    '{ for (i = 2; i <= NF; i++) if (index($i, "p_ermit-") == 1 && index($i, commit)) print $i }')
  [ -n "$lwheel" ] && [ "$RELEASE_STATE" = "false SHA256SUMS $lwheel $linux" ] \
    || stop "the release $TAG is not published with exactly SHA256SUMS, $linux and the wheel of that commit; it says (draft, then the assets): $RELEASE_STATE"
  mkdir "$WORK/fetched" || stop "cannot make $WORK/fetched"
  limited "$CALL_LIMIT" "$GH" release download "$TAG" --repo "$REPO" --pattern SHA256SUMS --dir "$WORK/fetched" > "$WORK/download" 2>&1 < /dev/null \
    || stop_with "$WORK/download" "cannot fetch SHA256SUMS of the release $TAG"
  sum=$(awk -v want="$linux" 'length($1) == 64 && $1 !~ /[^0-9a-f]/ && $0 == $1 "  " want { print }' "$WORK/fetched/SHA256SUMS")
  [ -n "$sum" ] || stop_with "$WORK/fetched/SHA256SUMS" "SHA256SUMS of the release $TAG has no line of $linux"
  done_step "the release $TAG is published with its three assets"

  # -- 8. the Mac's two releases and the lines for the mayor -------------------------------------------------------------------
  step 8 "the releases mac-unsigned-$TAG and mac-$TAG"
  UNSIGNED=mac-unsigned-$TAG MAC=mac-$TAG
  for f in "$BUILD/out/$ARCHIVE" "$BUILD/wheel/$WHEEL" "$BUILD/SHA256SUMS" "$ARCHIVES/$TAG/mac/release/$PKG" "$ARCHIVES/$TAG/mac/release/SHA256SUMS"; do
    [ -f "$f" ] && [ ! -L "$f" ] || stop "$f is not there: the record $RECORD names files this Mac no longer has; tell the mayor"
  done
  [ "$(hex "$BUILD/out/$ARCHIVE")" = "$ARCHIVE_DIGEST" ] && [ "$(hex "$BUILD/wheel/$WHEEL")" = "$WHEEL_DIGEST" ] \
    && [ "$(hex "$ARCHIVES/$TAG/mac/release/$PKG")" = "$PKG_DIGEST" ] \
    || stop "a file of the promotion of $TAG is not the one its record names (digests): nothing of the Mac is published"
  {
    echo "The unsigned archive of the release $TAG for macOS on arm64: pledge, pact and preserve, of the commit"
    echo "$COMMIT, and the wheel of the Python package p_ermit of that commit. They were built once, by the dry run $DRY_URL"
    echo "(its artifact $ART_MAC, sha256:$ART_DIGEST), and are published as that run made them. The programs and the wheel's module"
    echo "carry the linker's ad-hoc signature only, and neither has an attestation. pledge --version names $TAG."
    echo
    echo "    sha256:$ARCHIVE_DIGEST  $ARCHIVE"
    echo "    sha256:$WHEEL_DIGEST  $WHEEL"
  } > "$WORK/notes-unsigned.md" || stop "cannot write the notes of $UNSIGNED"
  {
    echo "The signed and notarized package of the release $TAG for macOS on arm64: pledge, pact, preserve and the apps of pledge"
    echo "and preserve, of the commit $COMMIT. pledge --version names $TAG. It was made from the unsigned archive of the dry run"
    echo "$DRY_URL, as that run built it:"
    echo
    echo "    the dry run's artifact $ART_MAC   sha256:$ART_DIGEST"
    echo "    the unsigned archive ($UNSIGNED)  sha256:$ARCHIVE_DIGEST"
    echo "    this package                      sha256:$PKG_DIGEST"
  } > "$WORK/notes-package.md" || stop "cannot write the notes of $MAC"
  ( cd "$BUILD/out" && mkdir "$WORK/unsigned" && cp "$ARCHIVE" "$BUILD/wheel/$WHEEL" "$BUILD/SHA256SUMS" "$WORK/unsigned/" ) || stop "cannot gather the assets of $UNSIGNED"
  ( cd "$WORK/unsigned" && mac_release "$UNSIGNED" "$WORK/notes-unsigned.md" "$ARCHIVE" "$WHEEL" SHA256SUMS ) || exit 1
  ( cd "$ARCHIVES/$TAG/mac/release" && mac_release "$MAC" "$WORK/notes-package.md" "$PKG" SHA256SUMS ) || exit 1
  done_step "both are published"
  echo
  echo "send these to the mayor (a site pins them; they are no secret):"
  echo "$sum"
  echo "https://github.com/$REPO/releases/download/$TAG/$linux"
  echo "\"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$ARCHIVE_DIGEST\"}   the unsigned Mac archive, https://github.com/$REPO/releases/download/$UNSIGNED/$ARCHIVE"
  echo "\"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$PKG_DIGEST\"}   the signed Mac package, https://github.com/$REPO/releases/download/$MAC/$PKG"
  echo "built, tested and attested (Linux) and built and tested (Mac) by the dry run $DRY_URL; the tag's run only published it"
  reported_red "tests that were red and reported by the Mac job, not stopping this release (send these too):"
  echo
  echo "The release $TAG is published."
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
