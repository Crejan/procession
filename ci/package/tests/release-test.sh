#!/bin/sh
# Tests of release.sh's flow, the promotion of a dry run, on any machine with git, jq and python3:
#   sh ci/package/tests/release-test.sh
# What it protects, each check named by its property:
#   a_release_tag_is_pushed_only_after_a_green_dry_run_of_that_commit_and_the_typed_tag_name
#   the_promotion_signs_only_the_bytes_whose_digest_the_dry_run_recorded
#   no_call_to_github_waits_without_a_limit
#   a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
# and that a red run names its failed job and step and keeps its log or gives the commands for it, that a second run goes on
# where the first stopped, and that what is published of the Mac is the artifact's files and the package that was signed. The
# last property has two halves: the script takes only a green dry run on agent/candidate whose two jobs are green and whose
# artifacts are there, and names it; and the workflow's shape (read as text, `workflow_shape`): the one build and the
# attestation are in the dry run's job, and the job that runs for a tag has no build, takes the newest green dry run of the
# tag's commit by workflow_dispatch, and verifies the attestation before it publishes.
# GitHub is a bare repository that git reaches through a stand-in for ssh, so pushes are git's own; gh is a stand-in that
# answers from files and puts the script's own --jq through jq: the runs, their jobs, the artifacts (with the digest GitHub
# records), the artifact's zip, a job's log and the releases with their assets. sign-mac.sh is a stand-in that makes a package
# and stops where the digest it is given is not the archive's: it does not model the real one (that is run-tests.sh, on a Mac).
# unzip is a stand-in on python3. uname, id, date, sleep and mktemp are stand-ins. WHAT THIS DOES NOT TEST: that GitHub and gh
# take these calls and answer like this (the paths and fields of the Actions API, the artifact's digest field, the job's log
# and its redirects, head_branch of a tag's run, what a run's states are), and anything a Mac does: the keychain, the notary,
# unzip, perl, ps and the signals are this system's or stand-ins. A stand-in that hangs is a process that waits, not a
# connection that stalls, and it lets its call's limit run out itself, with the signal of limited's alarm: that release.sh's
# calls get the limits it names is read from the script; that the alarm comes is one case of limited alone.
# release.sh runs as a copy in which the one line that fixes the PATH puts the stand-ins first. It writes only under a
# directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
unset CLAUDECODE CDPATH
# Not the account's git settings: a signing of commits or tags there would stop the test's own.
GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_GLOBAL
HERE=$(cd "$(dirname "$0")" && pwd -P)
ROOT=$(cd "$HERE/../../.." && pwd -P)
. "$HERE/../../hand-test/tests/time-limit.sh" || exit 2
for tool in jq python3; do
  command -v "$tool" > /dev/null 2>&1 || { echo "STOP: $tool is not installed: the stand-ins for gh and unzip answer through it"; exit 2; }
done
T=$(mktemp -d "${TMPDIR:-/tmp}/release-test.XXXXXX") || { echo "STOP: cannot make a directory"; exit 2; }
T=$(cd "$T" && pwd -P)
trap 'rm -rf "${T:?}"' EXIT
FAILED=0
ok() { echo "PASS: $*"; }
bad() { FAILED=1; echo "FAIL: $*"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
has() { if grep -qF -- "$2" "$T/out"; then ok "$1"; else bad "$1: '$2' is not in what it printed"; sed 's/^/    | /' "$T/out"; fi; }
hasnot() { if grep -qF -- "$2" "$T/out"; then bad "$1: '$2' is in what it printed"; else ok "$1"; fi; }

# -- the stand-ins ----------------------------------------------------------------------------------------------------------
BIN=$T/bin
mkdir "$BIN" || exit 2
fake() { cat > "$BIN/$1" && chmod 0755 "$BIN/$1" || exit 2; }
fake uname <<'FAKE'
#!/bin/sh
case "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) echo Darwin ;; esac
FAKE
fake id <<'FAKE'
#!/bin/sh
echo 501
FAKE
fake date <<'FAKE'
#!/bin/sh
[ "$*" = +%Y-%m-%d ] && { echo 2026-12-08; exit 0; }
exec /bin/date "$@"
FAKE
fake sleep <<'FAKE'
#!/bin/sh
exit 0
FAKE
# unzip -q ZIP -d DIR
fake unzip <<'FAKE'
#!/bin/sh
exec python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$2" "$4"
FAKE
# trouble WHAT: where $STATE/hang-WHAT or fail-WHAT counts more than 0, this call of WHAT hangs or fails, and the count
# goes down. A call that hangs has a child that waits at a pipe nobody writes to (its pid in $STATE/hung); then its limit
# runs out: the perl of limited above it gets the signal its own alarm would send.
fake trouble <<'FAKE'
#!/bin/sh
for how in hang fail; do
  n=$(cat "$STATE/$how-$1" 2> /dev/null || echo 0)
  [ "$n" -gt 0 ] || continue
  echo $((n - 1)) > "$STATE/$how-$1"
  if [ "$how" = hang ]; then
    cat "$STATE/never" &
    echo "$!" >> "$STATE/hung"
    p=$$
    while [ "$p" -gt 1 ]; do
      p=$(ps -o ppid= -p "$p" | tr -d ' ')
      case "$(ps -o comm= -p "$p")" in *perl*) kill -ALRM "$p"; break ;; esac
    done
    wait
  else
    echo 'Get "https://api.github.com/...": read: operation timed out' >&2
  fi
  exit 1
done
FAKE
# git's way to GitHub: the command it sends over ssh, served from the bare repository.
fake ssh <<'FAKE'
#!/bin/sh
for last; do :; done
"$FAKE_BIN/trouble" ssh || exit 1
case "$last" in
  "git-upload-pack "*) exec git upload-pack "$GITHUB_DIR" ;;
  "git-receive-pack "*) exec git receive-pack "$GITHUB_DIR" ;;
esac
exit 1
FAKE
# gh: the runs are lines "id event commit ref status result" in $STATE/runs, newest first. A tag release-* in the bare
# repository gets its run, as the workflow's trigger gives it one. Each look at one run moves it on: queued, in_progress,
# completed. $STATE/dry-result and tag-result say how those runs end. The jobs of a run follow its state; $STATE/mac-queued
# keeps the Mac job queued, and $STATE/mac-job-result gives it another result than the run's. The artifacts of a run are
# x86_64-linux and arm64-darwin, the second with the digest in $STATE/zip-digest (none where $STATE/no-digest is); the files
# $STATE/artifact-gone name the runs whose artifact has expired. The releases are the directories $STATE/rel/NAME.
fake gh <<'FAKE'
#!/bin/sh
echo "gh $*" >> "$STATE/calls"
touch "$STATE/runs"
R=$STATE/rel
new_run() { # event commit ref
  n=$(($(cat "$STATE/last-id" 2> /dev/null || echo 100) + 1)); echo "$n" > "$STATE/last-id"
  { echo "$n $1 $2 $3 queued -"; cat "$STATE/runs"; } > "$STATE/runs.new" && mv "$STATE/runs.new" "$STATE/runs"
}
git -C "$GITHUB_DIR" for-each-ref 'refs/tags/release-*' --format='%(refname:strip=2) %(objectname)' | while read -r tag sha; do
  awk -v t="$tag" '$2 == "push" && $4 == t { f = 1 } END { exit !f }' "$STATE/runs" || new_run push "$sha" "$tag"
done
as_json() {
  jq -R -s 'split("\n") | map(select(length > 0) | split(" ") | {id: (.[0] | tonumber), event: .[1], head_sha: .[2],
    head_branch: .[3], status: .[4], conclusion: (if .[5] == "-" then null else .[5] end),
    html_url: ("https://github.com/example/things/actions/runs/" + .[0])})'
}
jq_of() { while [ "$#" -gt 1 ]; do [ "$1" != --jq ] || { echo "$2"; return; }; shift; done; }
# has_arg NAME ARGS...: NAME is one of the arguments. after NAME ARGS...: the argument after NAME.
has_arg() { n=$1; shift; for a in "$@"; do [ "$a" = "$n" ] && return 0; done; return 1; }
after() { n=$1; shift; while [ "$#" -gt 1 ]; do if [ "$1" = "$n" ]; then printf '%s\n' "$2"; return; fi; shift; done; }
run_id() { id=${1#repos/example/things/actions/runs/}; echo "${id%%/*}"; }
case "$1 $2" in
  "api repos/example/things/actions/runs/"*"/jobs?per_page=100")
    "$FAKE_BIN/trouble" jobs || exit 1
    id=$(run_id "$2")
    set -- $(awk -v i="$id" '$1 == i { print $5, $6 }' "$STATE/runs") "$@"
    status=$1 result=$2; shift 2
    macstatus=$status macresult=$result
    case "$result" in failure|cancelled) macresult=success ;; esac
    if [ -f "$STATE/mac-queued" ] && [ "$status" != completed ]; then macstatus=queued; fi
    if [ -f "$STATE/mac-job-result" ] && [ "$status" = completed ]; then macresult=$(cat "$STATE/mac-job-result"); fi
    jq -n --arg s "$status" --arg r "$result" --arg ms "$macstatus" --arg mr "$macresult" '{jobs: [
      {name: "build-x86_64-linux", id: 501, status: $s, conclusion: (if $r == "-" then null else $r end), steps: [
        {name: "Set up job", conclusion: "success"},
        {name: "Clone, fetch, tests", conclusion: (if $r == "-" then null else $r end)}, {name: "Post", conclusion: "success"}]},
      {name: "build-arm64-darwin", id: 502, status: $ms, conclusion: (if $mr == "-" then null else $mr end), steps: []}]}' \
      | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/workflows/release.yml/runs?"*)
    sha=${2#*head_sha=}; sha=${sha%%&*}
    event=${2#*event=}; event=${event%%&*}
    awk -v s="$sha" -v e="$event" '$2 == e && $3 == s' "$STATE/runs" | as_json | jq '{workflow_runs: .}' | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/runs/"*"/artifacts?"*)
    id=$(run_id "$2")
    sha=$(awk -v i="$id" '$1 == i { print $3 }' "$STATE/runs")
    digest=$(cat "$STATE/zip-digest" 2> /dev/null || echo sha256:none); [ ! -f "$STATE/no-digest" ] || digest=''
    exp() { if grep -qx "$id" "$STATE/artifact-gone" 2> /dev/null; then echo true; else echo false; fi; }
    jq -n --arg s "$sha" --arg d "$digest" --argjson e "$(exp)" --argjson l "$((8000 + id))" --argjson m "$((9000 + id))" '{artifacts: [
      {name: "x86_64-linux", id: $l, expired: $e, digest: "sha256:linux", workflow_run: {head_sha: $s}},
      {name: "arm64-darwin", id: $m, expired: $e, digest: (if $d == "" then null else $d end), workflow_run: {head_sha: $s}}]}' \
      | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/artifacts/"*"/zip")
    "$FAKE_BIN/trouble" zip || exit 1
    if [ -f "$STATE/zip-tamper" ]; then cat "$STATE/artifact.tampered.zip"; else cat "$STATE/artifact.zip"; fi ;;
  "api repos/example/things/actions/jobs/"*"/logs")
    "$FAKE_BIN/trouble" joblog || exit 1
    cat "$STATE/job.log" ;;
  "api repos/example/things/actions/runs/"*)
    "$FAKE_BIN/trouble" state || exit 1
    id=${2##*/}
    result=$(awk -v i="$id" -v d="$(cat "$STATE/dry-result" 2> /dev/null || echo success)" \
      -v t="$(cat "$STATE/tag-result" 2> /dev/null || echo success)" '$1 == i { print ($2 == "push" && $4 ~ /^release-/ ? t : d) }' "$STATE/runs")
    stay=0; [ ! -f "$STATE/mac-queued" ] || stay=1
    awk -v i="$id" -v r="$result" -v stay="$stay" '$1 == i && !stay { if ($5 == "queued") $5 = "in_progress"; else if ($5 == "in_progress") { $5 = "completed"; $6 = r } } { print }' \
      "$STATE/runs" > "$STATE/runs.new" && mv "$STATE/runs.new" "$STATE/runs"
    set -- "$@" "$(awk -v i="$id" '$1 == i' "$STATE/runs")"
    for line; do :; done
    echo "$line" | awk '$5 == "completed" { print "ended " $2 " " $3 " " $6 }' >> "$STATE/events"
    case "$line" in
      *" push "*" release-"*" completed success")
        echo "$line" | { read -r _ _ sha tag _; short=$(echo "$sha" | cut -c 1-12)
          mkdir -p "$R/$tag/assets" && echo false > "$R/$tag/draft"
          printf '%064d  procession-%s-x86_64-linux.tar.gz\n%064d  p_ermit-0.1.0+g%s-cp312-abi3-manylinux_2_41_x86_64.whl\n' \
            7 "$short" 8 "$short" > "$R/$tag/assets/SHA256SUMS"
          echo linux > "$R/$tag/assets/procession-$short-x86_64-linux.tar.gz"
          echo wheel > "$R/$tag/assets/p_ermit-0.1.0+g$short-cp312-abi3-manylinux_2_41_x86_64.whl"; } ;;
    esac
    echo "$line" | as_json | jq '.[0]' | jq -r "$(jq_of "$@")" ;;
  "run view")
    "$FAKE_BIN/trouble" log || exit 1
    printf 'build-x86_64-linux\ttests\tthe first line of the failing job\n'
    printf 'build-x86_64-linux\ttests\tthe last line of the failing job\n' ;;
  "release view")
    [ -d "$R/$3" ] || { echo "release not found" >&2; exit 1; }
    "$FAKE_BIN/trouble" releaseview || exit 1
    names=$(ls "$R/$3/assets" | jq -R -s 'split("\n") | map(select(length > 0) | {name: .})')
    jq -n --argjson a "$names" --argjson d "$(cat "$R/$3/draft")" --arg u "https://github.com/example/things/releases/tag/$3" \
      '{isDraft: $d, assets: $a, url: $u}' | jq -r "$(jq_of "$@")" ;;
  "release download")
    tag=$3; dir=$(after --dir "$@"); pattern=$(after --pattern "$@")
    [ -d "$R/$tag/assets" ] || { echo "release not found"; exit 1; }
    if [ -n "$pattern" ]; then cp "$R/$tag/assets/$pattern" "$dir/" || exit 1; else cp "$R/$tag/assets/"* "$dir/" || exit 1; fi
    case "${FAKE_UPLOAD:-} $tag" in
      "changed mac-"*) for f in "$dir"/*.pkg "$dir"/*.tar.gz; do if [ -f "$f" ]; then echo changed >> "$f"; fi; done ;;
    esac ;;
  "release create")
    tag=$3
    [ ! -d "$R/$tag" ] || { echo "release $tag exists"; exit 1; }
    mkdir -p "$R/$tag/assets" || exit 1
    echo true > "$R/$tag/draft"
    after --target "$@" > "$R/$tag/target"; cp "$(after --notes-file "$@")" "$R/$tag/notes" || exit 1
    shift 3
    for f in "$@"; do case "$f" in --*) break ;; esac; cp "$f" "$R/$tag/assets/" || exit 1; done
    echo "created $tag $(cat "$R/$tag/target")" >> "$STATE/events" ;;
  "release edit")
    has_arg --draft=false "$@" || { echo "the stand-in edits only --draft=false"; exit 99; }
    echo false > "$R/$3/draft"
    echo "published $3" >> "$STATE/events" ;;
  *) echo "the stand-in for gh does not know: $*" >&2; exit 99 ;;
esac
FAKE

# -- the checkout, GitHub and the artifact ---------------------------------------------------------------------------------------
TODAY=release-2026-12-08
# world: a new GitHub, checkout and home: main and GitHub's main at OLD, agent/candidate one commit further, at NEW, here and
# on GitHub. The checkout is detached at the candidate.
world() {
  W=$T/w
  rm -rf "${W:?}"
  CO=$W/checkout STATE=$W/state GITHUB_DIR=$W/github.git
  mkdir -p "$CO/ci/package" "$CO/crates/p-ledge/mac/hand-test" "$STATE" "$W/home/procession-archives" || exit 2
  sed 's|^PATH=/usr/bin:/bin:/usr/sbin:/sbin$|PATH=$FAKE_BIN:/usr/bin:/bin:/usr/sbin:/sbin|' "$ROOT/ci/package/release.sh" > "$CO/ci/package/release.sh"
  grep -q '^PATH=\$FAKE_BIN:' "$CO/ci/package/release.sh" || { echo "STOP: release.sh has no line that fixes its PATH"; exit 2; }
  cp "$ROOT/ci/package/mac-values.sh" "$CO/ci/package/" && cp "$ROOT/crates/p-ledge/mac/hand-test/found.sh" "$CO/crates/p-ledge/mac/hand-test/" || exit 2
  # sign-mac.sh: no keychain; it stops where the archive is not the one whose digest it is given, as the real one does, and it
  # makes the package in the directory the real one does.
  cat > "$CO/ci/package/sign-mac.sh" <<'FAKE'
#!/bin/sh
echo "sign-mac $*" >> "$STATE/events"
tag=$1; shift
while [ "$#" -gt 0 ]; do
  case "$1" in --commit) commit=$2; shift 2 ;; --archive-digest) given=$2; shift 2 ;; --repo) shift 2 ;; *) echo "STOP: stand-in: option $1" >&2; exit 2 ;; esac
done
[ "${FAIL_SIGN:-}" != 1 ] || { echo "STOP: stand-in: sign-mac.sh stops"; exit 1; }
built=$HOME/procession-archives/$tag/mac-build/out
for archive in "$built"/procession-*-arm64-darwin.tar.gz; do :; done
digest=$(shasum -a 256 < "$archive" | cut -d ' ' -f 1)
[ "$digest" = "$given" ] || { echo "STOP: stand-in: the archive has not the digest $given"; exit 1; }
work=$HOME/procession-archives/$tag/mac
if [ -e "$work" ] && [ -n "$(ls -A "$work")" ]; then echo "STOP: stand-in: $work is not empty"; exit 1; fi
mkdir -p "$work/release" || exit 1
echo "a signed package of $tag, commit $commit" > "$work/release/procession-$tag-arm64.pkg"
( cd "$work/release" && shasum -a 256 "procession-$tag-arm64.pkg" > SHA256SUMS )
echo "signed $tag" >> "$STATE/events"
FAKE
  git init -q --bare "$GITHUB_DIR" && git init -q "$CO" && git -C "$CO" symbolic-ref HEAD refs/heads/main || exit 2
  git -C "$CO" config user.name test && git -C "$CO" config user.email test@example.invalid || exit 2
  git -C "$CO" add -A && git -C "$CO" commit -qm old || exit 2
  OLD=$(git -C "$CO" rev-parse HEAD)
  git -C "$CO" push -q "$GITHUB_DIR" main || exit 2
  git -C "$CO" remote add origin git@github.com:example/things.git
  echo more > "$CO/more" && git -C "$CO" add more && git -C "$CO" commit -qm new || exit 2
  NEW=$(git -C "$CO" rev-parse HEAD)
  git -C "$CO" branch agent/candidate && git -C "$CO" reset -q --hard "$OLD" && git -C "$CO" switch -q --detach agent/candidate || exit 2
  git -C "$CO" push -q "$GITHUB_DIR" agent/candidate || exit 2
  SHORT=$(echo "$NEW" | cut -c 1-12)
  NAME=procession-$SHORT-arm64-darwin
  WHEEL=p_ermit-0.1.0+g$SHORT-cp312-abi3-macosx_11_0_arm64.whl
  artifact
}
# artifact: the Mac job's artifact of NEW as the dry run left it: the files, their zip with the digest
# GitHub records, and the job's log with the lines of SHA256SUMS. ART_COMMIT and ART_RELEASE, set in a subshell, say what BUILD-INFO names;
# ART_BYTES=other makes the archive differ from what SHA256SUMS names; ART_LOG=none leaves the lines out of the log.
artifact() {
  A=$STATE/art
  rm -rf "${A:?}"
  mkdir -p "$A/files" "$A/pk/$NAME" || exit 2
  { echo "commit: ${ART_COMMIT:-$NEW}"; echo "release: ${ART_RELEASE:-$TODAY}"; } > "$A/pk/$NAME/BUILD-INFO"
  ( cd "$A/pk" && tar -czf "$A/files/$NAME.tar.gz" "$NAME" ) || exit 2
  echo "a wheel" > "$A/files/$WHEEL"
  ( cd "$A/files" && shasum -a 256 "$NAME.tar.gz" "$WHEEL" > SHA256SUMS ) || exit 2
  [ "${ART_BYTES:-}" != other ] || echo "not the bytes the digest was taken of" >> "$A/files/$WHEEL"
  printf '%s for %s\nred, reported: test: the_mac_part::holds, log /x/test.log\nnot run: reserve-engine SKIPPED: restic is not on the PATH\n' \
    "2026-12-08 10:00" "$TODAY" > "$A/files/mac-tests.txt"
  names="SHA256SUMS mac-tests.txt $NAME.tar.gz $WHEEL"
  ZIP='import sys, os, zipfile
z = zipfile.ZipFile(sys.argv[1], "w")
for f in sys.argv[3:]: z.write(os.path.join(sys.argv[2], f), f)
z.close()'
  # shellcheck disable=SC2086
  python3 -I -c "$ZIP" "$STATE/artifact.zip" "$A/files" $names || exit 2
  # shellcheck disable=SC2086
  python3 -I -c "$ZIP" "$STATE/artifact.tampered.zip" "$A/files" $names || exit 2
  echo "a byte more" >> "$STATE/artifact.tampered.zip"
  echo "sha256:$(shasum -a 256 < "$STATE/artifact.zip" | cut -d ' ' -f 1)" > "$STATE/zip-digest"
  { echo "2026-12-08T10:00:00.0000000Z ##[group]Run sh ci/package/mac-dry-run.sh"
    if [ "${ART_LOG:-}" != none ]; then ( cd "$A/files" && sed 's/^/2026-12-08T10:09:09.1234567Z procession-sha256sums: /' SHA256SUMS ); fi
    echo "2026-12-08T10:09:10.0000000Z the dry run's Mac half is done"; } > "$STATE/job.log"
}
# dry_run_of EVENT RESULT: the dry run of NEW as a run that has ended.
dry_run_of() { echo "7 $1 $NEW agent/candidate completed $2" > "$STATE/runs"; }
# run ANSWER [NAME=VALUE...]: release.sh in the world, ANSWER on its input; sets RC; what it printed is in $T/out.
run() {
  answer=$1; shift
  : > "$STATE/events"
  : > "$STATE/calls"
  # Everything the run starts holds descriptor 9, a pipe: its reader comes to its end only once all of that has ended.
  rm -f "$STATE/held" "$STATE/all-gone" "$STATE/never"
  mkfifo "$STATE/held" "$STATE/never" || exit 2
  ( cat "$STATE/held" > /dev/null; : > "$STATE/all-gone" ) &
  # The kernel's limits end a run that spins or writes without end.
  printf '%s\n' "$answer" | ( cd "$CO" && ulimit -t 300 && ulimit -f 200000 && env HOME="$W/home" PATH="$BIN:$PATH" FAKE_BIN="$BIN" STATE="$STATE" \
    GITHUB_DIR="$GITHUB_DIR" GIT_SSH_COMMAND="$BIN/ssh" GIT_SSH_VARIANT=simple GIT_CONFIG_NOSYSTEM=1 "$@" sh ci/package/release.sh ) > "$T/out" 2>&1 9> "$STATE/held"
  RC=$?
}
there() { git -C "$GITHUB_DIR" rev-parse --verify --quiet "$1" || echo none; }
there_tags() { git -C "$GITHUB_DIR" tag --list | tr '\n' ' '; }
here_tags() { git -C "$CO" tag --list | tr '\n' ' '; }
# nothing_left WHAT COUNT: COUNT calls hung in the last run, and everything that run started has ended.
nothing_left() {
  same "$1: the calls that hung" "$(cat "$STATE/hung" 2> /dev/null | grep -c .)" "$2"
  if await "everything the run started to end" test -e "$STATE/all-gone"; then ok "$1"; else
    bad "$1"
    for pid in $(cat "$STATE/hung" 2> /dev/null); do kill "$pid" 2> /dev/null; done
  fi
}
# untouched WHAT: nothing was signed, pushed or published.
untouched() {
  same "$1: nothing is signed" "$(grep -c '^sign-mac' "$STATE/events")" 0
  same "$1: GitHub's main is not moved" "$(there refs/heads/main)" "$OLD"
  same "$1: no tag, here or on GitHub" "$(here_tags)$(there_tags)" ""
  same "$1: nothing is published" "$(ls "$STATE/rel" 2> /dev/null | grep -c .)" 0
}

# -- the dry run and the typed name ----------------------------------------------------------------------------------------------
P=a_release_tag_is_pushed_only_after_a_green_dry_run_of_that_commit_and_the_typed_tag_name
world
: > "$STATE/runs"
run "$TODAY"
same "$P: no dry run at all stops the run" "$RC" 1
has "$P: it says what to start" "there is no dry run of $SHORT on agent/candidate"
has "$P: with the command for a new one" "gh workflow run release.yml --repo example/things --ref agent/candidate"
untouched "$P: no dry run"
for result in failure cancelled; do
  dry_run_of push "$result"
  run "$TODAY"
  same "$P: a $result dry run stops the run" "$RC" 1
  untouched "$P: $result"
  has "$P: $result: the run's address" "https://github.com/example/things/actions/runs/7"
  has "$P: $result: the end of the failing job's log" "| build-x86_64-linux	tests	the last line of the failing job"
  has "$P: $result: the command for a new dry run" "gh workflow run release.yml --repo example/things --ref agent/candidate"
done
# A green run whose Mac job did not run is no dry run: both jobs must be green.
dry_run_of push success
echo skipped > "$STATE/mac-job-result"
run "$TODAY"
same "$P: a green run whose Mac job is not green stops the run" "$RC" 1
has "$P: and says which job" "its job build-arm64-darwin is not green: not taken"
untouched "$P: a Mac job that is not green"
rm -f "$STATE/mac-job-result"
# A dry run on another branch is not the candidate's.
echo "7 push $NEW feature completed success" > "$STATE/runs"
run "$TODAY"
same "$P: a green dry run on another branch is not taken" "$RC" 1
untouched "$P: another branch"
# A Mac job that no runner has taken: the run is waited for no longer than that.
echo "7 push $NEW agent/candidate in_progress -" > "$STATE/runs"
: > "$STATE/mac-queued"
run "$TODAY"
same "$P: a Mac job that waits for a runner stops the run" "$RC" 1
has "$P: with the command that starts the runner" "sh ci/runner/start.sh"
untouched "$P: a queued Mac job"
rm -f "$STATE/mac-queued"
# A run that is not ended is waited for, and taken when it is green.
echo "7 push $NEW agent/candidate queued -" > "$STATE/runs"
run "$TODAY"
same "$P: a dry run that is not ended is waited for and the release goes through" "$RC" 0
has "$P: it says that it waited" "a dry run of this commit is there, not ended"
# The name the dry run baked in is another commit's already: the candidate needs a new dry run.
world
dry_run_of push success
git -C "$CO" tag "$TODAY" "$OLD" && git -C "$CO" push -q "$GITHUB_DIR" "refs/tags/$TODAY" || exit 2
run "$TODAY"
same "$P: a name that is another commit's stops the run" "$RC" 1
has "$P: and says that the candidate needs a new dry run" "the candidate needs a new dry run, which picks another name"
same "$P: and pushes nothing" "$(there_tags)$(there refs/heads/main)" "$TODAY $OLD"
same "$P: and signs nothing" "$(grep -c '^sign-mac' "$STATE/events")" 0
# The word.
world
dry_run_of push success
run "other"
same "$P: another name than the tag's stops the run" "$RC" 1
same "$P: main is not pushed" "$(there refs/heads/main)" "$OLD"
same "$P: and no tag" "$(here_tags)$(there_tags)" ""
has "$P: the name asked for is the one baked into the archive" "type the tag, $TODAY, and press return"
has "$P: the question shows the three digests" "the unsigned archive  sha256:$(sed -n "s/^\\([0-9a-f]*\\)  $NAME.tar.gz\$/\\1/p" "$STATE/art/files/SHA256SUMS")"
same "$P: the package was signed before the question" "$(grep -c '^signed' "$STATE/events")" 1
run ""
same "$P: no answer stops the run" "$RC" 1
same "$P: and pushes no tag" "$(there_tags)" ""
has "$P: a second run does not sign again" "step 4: already signed for this archive"
same "$P: and signs nothing" "$(grep -c '^signed' "$STATE/events")" 0
rm -rf "$W/home/procession-archives/release-logs/work."* 2> /dev/null

# From the start in a new world, to see the order within one run.
world
dry_run_of push success
printf '#!/bin/sh\nwhile read -r _ _ ref; do echo "pushed $ref" >> "$STATE/events"; done\n' > "$GITHUB_DIR/hooks/post-receive"
chmod 0755 "$GITHUB_DIR/hooks/post-receive"
run "$TODAY"
same "the release goes through" "$RC" 0
same "$P: the order: signed, main, the tag, then the Mac's two releases" \
  "$(grep -e '^signed' -e '^pushed' -e '^ended push' -e '^created' -e '^published' "$STATE/events" | sed -e 's/^signed .*/signed/' -e 's/^ended push .*/tag run ended/' | tr '\n' ';')" \
  "signed;pushed refs/heads/main;pushed refs/tags/$TODAY;tag run ended;created mac-unsigned-$TODAY $NEW;published mac-unsigned-$TODAY;created mac-$TODAY $NEW;published mac-$TODAY;"
same "the tag on GitHub is the candidate" "$(there "refs/tags/$TODAY")" "$NEW"
same "and so is GitHub's main" "$(there refs/heads/main)" "$NEW"
has "the line for the mayor" "send these to the mayor (a site pins them; they are no secret):"
has "the archive's line of SHA256SUMS" "0000000000000000000000000000000000000000000000000000000000000007  procession-$SHORT-x86_64-linux.tar.gz"
has "the Mac's pin lines" "\"client_release\": {\"tag\": \"$TODAY\", \"sha256\": \"sha256:$(sed -n "s/^\\([0-9a-f]*\\)  $NAME.tar.gz\$/\\1/p" "$STATE/art/files/SHA256SUMS")\"}"
has "the last lines name the dry run" "by the dry run https://github.com/example/things/actions/runs/7; the tag's run only published it"
has "what the Mac job reported red is sent too" "      test: the_mac_part::holds, log /x/test.log"
has "every step with its time" "step 8: both are published ("
same "the log does not keep a team's id: none was in it" "$(grep -c TEAM123456 "$W"/home/procession-archives/release-logs/*.log)" 0
run ""
same "a run after the release asks nothing and succeeds" "$RC" 0
has "it says already for the tag" "step 6: already past it: the tag is pushed"
has "and for the Mac's release" "the release mac-$TODAY: already published"
same "it signs, pushes and publishes nothing" "$(grep -c -e '^signed' -e '^sign-mac' -e '^created' -e '^published' "$STATE/events")" 0

# -- the promotion signs only what the dry run recorded --------------------------------------------------------------------------
P=the_promotion_signs_only_the_bytes_whose_digest_the_dry_run_recorded
world
dry_run_of push success
touch "$STATE/zip-tamper"
run "$TODAY"
same "$P: an artifact that is not the one GitHub recorded stops the run" "$RC" 1
has "$P: and the STOP says so" "and GitHub recorded sha256:"
untouched "$P: a changed zip"
world
dry_run_of push success
touch "$STATE/no-digest"
run "$TODAY"
same "$P: an artifact with no recorded digest is not taken" "$RC" 1
has "$P: and the STOP says so" "GitHub records no digest for the artifact arm64-darwin"
untouched "$P: no digest"
world
( ART_LOG=none; export ART_LOG; artifact )
dry_run_of push success
run "$TODAY"
same "$P: a SHA256SUMS that is not the one the Mac job printed stops the run" "$RC" 1
has "$P: and the STOP says so" "is not the one the Mac job printed into its log"
untouched "$P: a SHA256SUMS the log does not show"
world
( ART_BYTES=other; export ART_BYTES; artifact )
dry_run_of push success
run "$TODAY"
same "$P: files that are not the ones SHA256SUMS names stop the run" "$RC" 1
has "$P: and the STOP says so" "the files of the artifact are not the ones its SHA256SUMS names"
untouched "$P: files that SHA256SUMS does not name"
world
( ART_COMMIT=$OLD; export ART_COMMIT; artifact )
dry_run_of push success
run "$TODAY"
same "$P: an archive of another commit stops the run" "$RC" 1
has "$P: and the STOP says so" "does not name the candidate $NEW"
untouched "$P: an archive of another commit"
world
dry_run_of push success
run "$TODAY" FAIL_SIGN=1
same "$P: a signing that fails stops the run before any push" "$RC $(there refs/heads/main)" "1 $OLD"
same "$P: and no tag" "$(here_tags)$(there_tags)" ""
world
dry_run_of push success
run "$TODAY"
digest=$(sed -n "s/^\\([0-9a-f]*\\)  $NAME.tar.gz\$/\\1/p" "$STATE/art/files/SHA256SUMS")
same "$P: sign-mac.sh is given the candidate's commit and the archive's recorded digest, and no --publish" \
  "$(grep '^sign-mac' "$STATE/events")" "sign-mac $TODAY --repo example/things --commit $NEW --archive-digest $digest"
same "$P: the archive on this Mac is the artifact's, byte for byte" "$(cmp "$W/home/procession-archives/$TODAY/mac-build/out/$NAME.tar.gz" "$STATE/art/files/$NAME.tar.gz" && echo same)" same
same "$P: the unsigned release holds the artifact's files" \
  "$(cd "$STATE/rel/mac-unsigned-$TODAY/assets" && cmp "$NAME.tar.gz" "$STATE/art/files/$NAME.tar.gz" && cmp "$WHEEL" "$STATE/art/files/$WHEEL" \
    && cmp SHA256SUMS "$STATE/art/files/SHA256SUMS" && LC_ALL=C ls | tr '\n' ' ')" "SHA256SUMS $WHEEL $NAME.tar.gz "
same "$P: the package release holds the package that was signed, and its SHA256SUMS" \
  "$(cd "$STATE/rel/mac-$TODAY/assets" && cmp "procession-$TODAY-arm64.pkg" "$W/home/procession-archives/$TODAY/mac/release/procession-$TODAY-arm64.pkg" \
    && cmp SHA256SUMS "$W/home/procession-archives/$TODAY/mac/release/SHA256SUMS" && LC_ALL=C ls | tr '\n' ' ')" "SHA256SUMS procession-$TODAY-arm64.pkg "
has "$P: its notes state the artifact's digest, the archive's and the package's" "sha256:$(sed 's/^sha256://' "$STATE/zip-digest")"
same "$P: and the other two" "$(grep -c "sha256:$digest" "$STATE/rel/mac-$TODAY/notes") $(grep -c "sha256:$(cut -d ' ' -f 1 "$W/home/procession-archives/$TODAY/mac/release/SHA256SUMS")" "$STATE/rel/mac-$TODAY/notes")" "1 1"
world
dry_run_of push success
run "$TODAY" FAKE_UPLOAD=changed
same "$P: a release whose files come back changed is not published" "$RC $(grep -c '^published mac-' "$STATE/events")" "1 0"
has "$P: and the STOP names the file" "is not the file that was uploaded"

# -- a release publishes what its dry run built --------------------------------------------------------------------------------
P=a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
# The workflow's shape, as text. job NAME: the lines of one job of the workflow.
job_of() { awk -v n="$2" '/^jobs:/ { in_jobs = 1; next } in_jobs && /^  [A-Za-z0-9_-]+:/ { cur = $1 } in_jobs && cur == n ":" { print }' "$1"; }
# workflow_shape FILE: prints what is wrong with the shape of the workflow FILE, one line each; nothing where it is right.
workflow_shape() {
  jobs=$(awk '/^jobs:/ { in_jobs = 1; next } in_jobs && /^  [A-Za-z0-9_-]+:/ { sub(/:$/, "", $1); print $1 }' "$1")
  tag_job='' dry_job='' tag_n=0 dry_n=0
  for j in $jobs; do
    iff=$(job_of "$1" "$j" | sed -n 's/^    if: //p')
    case $iff in
      *"'push'"*) tag_job=$j tag_n=$((tag_n + 1)) ;;
      *"'workflow_dispatch'"*) dry_job=$j dry_n=$((dry_n + 1)) ;;
    esac
  done
  [ "$tag_n $dry_n" = "1 1" ] || { echo "not one job for the tag and one for the dry run, each by its own event ($tag_n, $dry_n)"; return; }
  job_of "$1" "$tag_job" > "$T/tag-job"
  job_of "$1" "$dry_job" > "$T/dry-job"
  for word in docker cargo build-in-container package.sh wheel.sh actions/checkout attest-build-provenance upload-artifact 'needs:' 'id-token' 'attestations: write'; do
    ! grep -qF -- "$word" "$T/tag-job" || echo "the tag's job has '$word'"
  done
  for word in 'gh run download' 'gh attestation verify' 'workflow_dispatch' 'head_branch == "main"' 'conclusion == "success"' \
    '.head_sha == $sha' '--source-ref refs/heads/main' '--source-digest "$GITHUB_SHA"' '--signer-workflow' 'attestations: read' 'contents: write'; do
    grep -qF -- "$word" "$T/tag-job" || echo "the tag's job has no '$word'"
  done
  for word in 'docker run' 'actions/attest-build-provenance' 'actions/upload-artifact' 'id-token: write' 'attestations: write'; do
    grep -qF -- "$word" "$T/dry-job" || echo "the dry run's job has no '$word'"
  done
  ! grep -qF -- 'contents: write' "$T/dry-job" || echo "the dry run's job may write contents"
  ! grep -qF -- 'gh release' "$T/dry-job" || echo "the dry run's job makes a release"
}
shape=$(workflow_shape "$ROOT/.github/workflows/release.yml")
same "$P: the workflow's dry run builds and attests, and its tag run only verifies and publishes" "$shape" ""

# Only a green dry run on the candidate with both artifacts of the commit is taken; any other is not.
world
dry_run_of push success
echo 7 > "$STATE/artifact-gone"
run "$TODAY"
same "$P: a green dry run whose artifacts are gone is not taken" "$RC" 1
has "$P: and it says why" "has no unexpired artifact x86_64-linux of this commit (kept 7 days): not taken"
untouched "$P: expired artifacts"
world
{ echo "9 push $NEW agent/candidate completed failure"; echo "7 push $NEW agent/candidate completed success"; } > "$STATE/runs"
run "$TODAY"
same "$P: an older green dry run is taken where the newest is red" "$RC" 0
has "$P: and is named" "green, both jobs, both artifacts: https://github.com/example/things/actions/runs/7"
world
echo "7 workflow_dispatch $NEW agent/candidate completed success" > "$STATE/runs"
run "$TODAY"
same "$P: a green dry run by dispatch on the candidate is taken as it is" "$RC" 0
has "$P: the release says the dry run it came from" "built, tested and attested (Linux) and built and tested (Mac) by the dry run https://github.com/example/things/actions/runs/7"

# -- no call without a limit ------------------------------------------------------------------------------------------------------
P=no_call_to_github_waits_without_a_limit
calls=$(grep -E '^[^#]*("\$GH" [a-z]+ |git .* (ls-remote|push|fetch|pull|clone) )' "$ROOT/ci/package/release.sh" | grep -v 'case "\$GH" in')
[ -n "$calls" ] && ok "$P: the calls of release.sh are found" || bad "$P: the calls of release.sh are found"
same "$P: every call of gh and of git to the remote goes through limited" \
  "$(printf '%s\n' "$calls" | grep -v 'limited "\$[A-Z]*_LIMIT" ')" ""

# limited itself, with its own alarm, on a command that does not end: no other call is under this limit.
eval "$(sed -n '/^limited() {$/,/^}$/p' "$ROOT/ci/package/release.sh")"
limited 1 /bin/sleep "$HANG_GUARD" > "$T/out" 2>&1
same "$P: a command that does not end is ended at its limit" "$?" 124
has "$P: the alarm says so" "no answer within 1 s: sleep was ended"
read_limit=$(sed -n 's/^READ_LIMIT=\([0-9]*\)$/\1/p' "$ROOT/ci/package/release.sh")
call_limit=$(sed -n 's/^CALL_LIMIT=\([0-9]*\)$/\1/p' "$ROOT/ci/package/release.sh")

world
dry_run_of push success
echo 1 > "$STATE/hang-ssh"
run "$TODAY"
same "$P: git's read that hangs ends the run" "$RC $(there refs/heads/main)" "1 $OLD"
has "$P: and says that it ended it" "no answer within $call_limit s: git was ended"
nothing_left "$P: nothing git started is left" 1

world
echo "7 push $NEW agent/candidate in_progress -" > "$STATE/runs"
echo failure > "$STATE/dry-result"
echo 1 > "$STATE/hang-state"
echo 1 > "$STATE/hang-log"
run "$TODAY"
has "$P: a read of the run that hangs is asked again, and says so" \
  "GitHub did not say how the run is (no answer within $read_limit s: gh was ended); asked again"
has "$P: a log that hangs is given up" \
  "the failing job's log could not be had (no answer within $call_limit s: gh was ended). This command fetches it"
kept=$(ls "$W"/home/procession-archives/release-logs/release-*.log | sed 's/\.log$//')-run-7-failed.log
has "$P: the command for it, complete" "       gh run view 7 --repo example/things --log-failed > '$kept'"
has "$P: the STOP names the failed job and step without the log" \
  'STOP: the dry run ended with failure, job build-x86_64-linux, step "Clone, fetch, tests": https://github.com/example/things/actions/runs/7. No tag'
nothing_left "$P: nothing gh started is left" 2
untouched "$P: a hung read"

world
echo "7 push $NEW agent/candidate in_progress -" > "$STATE/runs"
echo failure > "$STATE/dry-result"
echo 1 > "$STATE/fail-jobs"
echo 1 > "$STATE/fail-log"
run "$TODAY"
has "a failed read of the jobs is asked again" "the jobs of the run could not be read (Get "
has "a log that fails: one line says so" "the failing job's log could not be had (Get \"https://api.github.com/...\": read: operation timed out)."
same "a log that fails: no file passes for it" "$(ls "$W"/home/procession-archives/release-logs/ | grep -c failed)" 0
echo "7 push $NEW agent/candidate in_progress -" > "$STATE/runs"
run "$TODAY"
set -- "$W"/home/procession-archives/release-logs/*-failed.log
has "a log that can be had is kept beside the run's log and named" "the whole of it, to send to the mayor: $1"
same "and is the whole of it" "$(grep -c 'line of the failing job' "$1")" 2

# -- what it refuses ----------------------------------------------------------------------------------------------------------------
world
dry_run_of push success
run "$TODAY" CLAUDECODE=1
same "an agent session is refused" "$RC $(there refs/heads/main)" "2 $OLD"
echo changed >> "$CO/more"
run "$TODAY"
same "a changed file stops the run" "$RC $(there refs/heads/main)" "1 $OLD"
has "and is named" "|  M more"
git -C "$CO" checkout -q -- more
git -C "$CO" switch -q --detach main
run "$TODAY"
same "a checkout that does not hold the candidate stops the run" "$RC" 1
has "and says what to do" "git switch --detach agent/candidate && sh ci/package/release.sh"
git -C "$GITHUB_DIR" update-ref refs/heads/agent/candidate "$OLD"
git -C "$CO" switch -q --detach agent/candidate
run "$TODAY"
same "an agent/candidate on GitHub that is not the checkout's stops the run" "$RC" 1
has "and says so" "agent/candidate on GitHub is $OLD, not the candidate of this checkout"
untouched "a candidate that GitHub does not have"

[ "$FAILED" = 0 ] && echo "all release.sh tests passed"
exit "$FAILED"
