#!/bin/sh
# Tests of release.sh's flow, with build-mac.sh --compile-only under it, on any machine with git and jq:
#   sh ci/package/tests/release-test.sh
# What it protects, each check named by its property:
#   a_release_tag_is_pushed_only_after_a_green_dry_run_of_that_commit_and_the_typed_tag_name
#   a_fault_a_macs_compiler_shows_stops_the_run_before_any_tag
#   a_red_test_of_the_gates_list_stops_before_anything_is_pushed
#   a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on
#   no_call_to_github_waits_without_a_limit
#   a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
# (the gate's list is ci/package/release-gate.list, the real one: the stand-in sweep names two steps, `test` and
# `release-script-test`) and that a red run names its failed job and step and keeps its log or gives the commands for it, that a second run goes
# on where the first stopped, that build-mac.sh does not run the tests a second time, and that the checkout is left ready
# for it. The last property has two halves: the script takes only a green dry run on main whose artifact is there and names it,
# and the workflow's shape (read as text, `workflow_shape`): the one build and the attestation are in the dry run's job, and
# the job that runs for a tag has no build, takes the newest green dry run of the tag's commit on main by workflow_dispatch,
# and verifies the attestation before it publishes.
# GitHub is a bare repository that git reaches through a stand-in for ssh, so pushes are git's own; gh is a stand-in that
# answers from files and puts the script's own --jq through jq. cargo, rustc, package.sh, wheel.sh, xcodebuild, swift, uname,
# id, date, sleep and mktemp are stand-ins, and the candidate's ci/sweep/sweep.sh is one with two steps: that the real
# sweep's steps run and pass on a Mac is not seen here. WHAT THIS DOES NOT TEST: that GitHub and gh take these calls and answer like
# this (the paths and fields of the Actions API, head_branch of a tag's run, what a run's states are), and anything a Mac
# does: no compiler here is Apple's, and perl, ps and the signals are this system's. A stand-in that hangs is a process that
# waits, not a connection that stalls, and it lets its call's limit run out itself, with the signal of limited's alarm: that
# release.sh's calls get the limits it names is read from the script; that the alarm comes is one case of limited alone.
# release.sh and build-mac.sh run as copies in which the one line that fixes the PATH puts the stand-ins first. It writes
# only under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
unset CLAUDECODE CDPATH
# Not the account's git settings: a signing of commits or tags there would stop the test's own.
GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_GLOBAL
HERE=$(cd "$(dirname "$0")" && pwd -P)
ROOT=$(cd "$HERE/../../.." && pwd -P)
. "$HERE/../../hand-test/tests/time-limit.sh" || exit 2
command -v jq > /dev/null 2>&1 || { echo "STOP: jq is not installed: the stand-in for gh answers through it"; exit 2; }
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
# The temporary directories that build-mac.sh and release.sh make under /tmp lie under the test's own.
fake mktemp <<'FAKE'
#!/bin/sh
case "$*" in
  "-d /tmp/pb.XXXXXX") exec /usr/bin/mktemp -d "$FAKE_TMP/pb.XXXXXX" ;;
  "-d /tmp/rt.XXXXXX") exec /usr/bin/mktemp -d "$FAKE_TMP/rt.XXXXXX" ;;
esac
exec /usr/bin/mktemp "$@"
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
fake security <<'FAKE'
#!/bin/sh
exit 1
FAKE
fake xcodebuild <<'FAKE'
#!/bin/sh
echo "Xcode 99.0"
FAKE
fake swift <<'FAKE'
#!/bin/sh
echo "Swift version 99.0"
FAKE
fake rustc <<'FAKE'
#!/bin/sh
echo "rustc 1.97.0 (stand-in)"
FAKE
fake cargo <<'FAKE'
#!/bin/sh
echo "cargo $*" >> "$STATE/events"
case "$1 ${FAIL_COMPILE:-}" in
  "test test")
    echo "error[E0425]: cannot find value \`nothing\` in this scope"
    echo "  --> crates/p-reserve/src/mac_only.rs:41:9"
    exit 101 ;;
esac
exit 0
FAKE
# gh: the runs are lines "id event commit ref status result" in $STATE/runs, newest first. A tag release-* in the bare
# repository gets its run, as the workflow's trigger gives it one. Each look at one run moves it on: queued, in_progress,
# completed. $STATE/dry-result and tag-result say how the runs end.
fake gh <<'FAKE'
#!/bin/sh
echo "gh $*" >> "$STATE/calls"
touch "$STATE/runs"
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
case "$1 $2" in
  "api repos/example/things/actions/runs/"*"/jobs?per_page=100")
    "$FAKE_BIN/trouble" jobs || exit 1
    jq -n '{jobs: [
      {name: "build-x86_64-linux", conclusion: "failure", steps: [{name: "Set up job", conclusion: "success"},
        {name: "Clone, fetch, tests", conclusion: "failure"}, {name: "Post", conclusion: "success"}]},
      {name: "publish", conclusion: "skipped", steps: []}]}' | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/workflows/release.yml/runs?"*)
    sha=${2#*head_sha=}; sha=${sha%%&*}
    event=${2#*event=}; event=${event%%&*}
    awk -v s="$sha" -v e="$event" '$2 == e && $3 == s' "$STATE/runs" | as_json | jq '{workflow_runs: .}' | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/runs/"*"/artifacts?"*)
    id=${2#repos/example/things/actions/runs/}; id=${id%%/*}
    sha=$(awk -v i="$id" '$1 == i { print $3 }' "$STATE/runs")
    expired=false; ! grep -qx "$id" "$STATE/artifact-gone" 2> /dev/null || expired=true
    jq -n --arg s "$sha" --argjson e "$expired" '{artifacts: [{name: "x86_64-linux", expired: $e, workflow_run: {head_sha: $s}}]}' | jq -r "$(jq_of "$@")" ;;
  "api repos/example/things/actions/runs/"*)
    "$FAKE_BIN/trouble" state || exit 1
    id=${2##*/}
    result=$(awk -v i="$id" -v d="$(cat "$STATE/dry-result" 2> /dev/null || echo success)" \
      -v t="$(cat "$STATE/tag-result" 2> /dev/null || echo success)" '$1 == i { print ($2 == "push" ? t : d) }' "$STATE/runs")
    awk -v i="$id" -v r="$result" '$1 == i { if ($5 == "queued") $5 = "in_progress"; else if ($5 == "in_progress") { $5 = "completed"; $6 = r } } { print }' \
      "$STATE/runs" > "$STATE/runs.new" && mv "$STATE/runs.new" "$STATE/runs"
    set -- "$@" "$(awk -v i="$id" '$1 == i' "$STATE/runs")"
    for line; do :; done
    echo "$line" | awk '$5 == "completed" { print "ended " $2 " " $3 " " $6 }' >> "$STATE/events"
    case "$line" in
      *" push "*" completed success")
        echo "$line" | { read -r _ _ sha tag _; short=$(echo "$sha" | cut -c 1-12)
          echo "$tag $short" > "$STATE/release-$tag"; } ;;
    esac
    echo "$line" | as_json | jq '.[0]' | jq -r "$(jq_of "$@")" ;;
  "workflow run")
    [ "$*" = "workflow run release.yml --repo example/things --ref main" ] || exit 99
    sha=$(git -C "$GITHUB_DIR" rev-parse refs/heads/main)
    echo "dispatch $sha" >> "$STATE/events"
    new_run workflow_dispatch "$sha" main ;;
  "run view")
    "$FAKE_BIN/trouble" log || exit 1
    printf 'build-x86_64-linux\ttests\tthe first line of the failing job\n'
    printf 'build-x86_64-linux\ttests\tthe last line of the failing job\n' ;;
  "release view")
    [ -f "$STATE/release-$3" ] || { echo "release not found" >&2; exit 1; }
    read -r _ short < "$STATE/release-$3"
    jq -n --arg s "$short" '{isDraft: false, assets: [{name: ("procession-" + $s + "-x86_64-linux.tar.gz")},
      {name: ("p_ermit-0.1.0+g" + $s + "-cp312-abi3-manylinux_2_41_x86_64.whl")}, {name: "SHA256SUMS"}]}' | jq -r "$(jq_of "$@")" ;;
  "release download")
    read -r _ short < "$STATE/release-$3"
    for last; do :; done
    printf '%064d  procession-%s-x86_64-linux.tar.gz\n%064d  p_ermit-0.1.0+g%s-cp312-abi3-manylinux_2_41_x86_64.whl\n' \
      7 "$short" 8 "$short" > "$last/SHA256SUMS" ;;
  "api --paginate")
    ref=${3#*matching-refs/tags/}
    git -C "$GITHUB_DIR" for-each-ref "refs/tags/$ref" --format='%(refname) %(objecttype) %(objectname)' ;;
  *) echo "the stand-in for gh does not know: $*" >&2; exit 99 ;;
esac
FAKE

# -- the checkout and GitHub ------------------------------------------------------------------------------------------------
TODAY=release-2026-12-08
# world: a new GitHub, checkout and home: main and GitHub's main at OLD, agent/main one commit further, at NEW.
world() {
  W=$T/w
  rm -rf "${W:?}"
  CO=$W/checkout STATE=$W/state GITHUB_DIR=$W/github.git
  mkdir -p "$CO/ci/package" "$CO/ci/linux" "$CO/crates/p-ledge/mac/hand-test" "$STATE" "$W/home/procession-archives" "$W/tmp" || exit 2
  for f in release.sh build-mac.sh; do
    sed 's|^PATH=/usr/bin:/bin:/usr/sbin:/sbin$|PATH=$FAKE_BIN:/usr/bin:/bin:/usr/sbin:/sbin|' "$ROOT/ci/package/$f" > "$CO/ci/package/$f"
    grep -q '^PATH=\$FAKE_BIN:' "$CO/ci/package/$f" || { echo "STOP: $f has no line that fixes its PATH"; exit 2; }
  done
  cp "$ROOT/ci/package/release-gate.list" "$CO/ci/package/" || exit 2
  cp "$ROOT/ci/package/mac-values.sh" "$CO/ci/package/" && cp "$ROOT/crates/p-ledge/mac/hand-test/found.sh" "$CO/crates/p-ledge/mac/hand-test/" || exit 2
  echo 'RUST=1.97.0' > "$CO/ci/linux/run.sh"
  cat > "$CO/ci/package/package.sh" <<'FAKE'
#!/bin/sh
echo "package.sh $*" >> "$STATE/events"
# As the real one's make does, it shows what it was given, the team among it.
echo "package.sh $*"
if [ "${FAIL_COMPILE:-}" = package ]; then
  echo "== swift build -c release --product preserve-app (mac/apps of the commit, in a copy)"
  echo "mac/apps/Sources/PreserveApp/Window.swift:12:7: error: cannot find 'nothing' in scope" >&2
  echo "FAIL: preserve's app: swift build ended with 1" >&2
  exit 1
fi
FAKE
  printf '#!/bin/sh\nexit 0\n' > "$CO/ci/package/wheel.sh"
  mkdir -p "$CO/ci/sweep" || exit 2
  cat > "$CO/ci/sweep/sweep.sh" <<'FAKE'
#!/bin/sh
# FAIL_TEST names a step that is red; $STATE/hang-STEP makes one that does not end.
[ "$1" != --test-steps ] || { echo test; echo release-script-test; exit 0; }
echo "mac-test $2 $(git rev-parse HEAD)" >> "$STATE/events"
"$FAKE_BIN/trouble" "$2" || exit 1
mkdir -p "$TMPDIR/sweep"
if [ "${FAIL_TEST:-}" = "$2" ]; then
  echo 'test the_mac_part::holds ... FAILED' > "$TMPDIR/sweep/$2.log"
  echo "$2 exit 101"
  exit 1
fi
[ "$2" != release-script-test ] || echo "reserve-engine SKIPPED: restic is not on the PATH"
echo "$2 exit 0"
FAKE
  printf 'the profile\n' > "$W/home/profile"
  ( umask 077; printf 'team=TEAM123456\nholder_profile=%s\n' "$W/home/profile" > "$W/home/procession-archives/mac-release.values" )
  git init -q --bare "$GITHUB_DIR" && git init -q "$CO" && git -C "$CO" symbolic-ref HEAD refs/heads/main || exit 2
  git -C "$CO" config user.name test && git -C "$CO" config user.email test@example.invalid || exit 2
  git -C "$CO" add -A && git -C "$CO" commit -qm old || exit 2
  OLD=$(git -C "$CO" rev-parse HEAD)
  git -C "$CO" push -q "$GITHUB_DIR" main || exit 2
  git -C "$CO" remote add origin git@github.com:example/things.git
  echo more > "$CO/more" && git -C "$CO" add more && git -C "$CO" commit -qm new || exit 2
  NEW=$(git -C "$CO" rev-parse HEAD)
  git -C "$CO" branch agent/main && git -C "$CO" reset -q --hard "$OLD" && git -C "$CO" switch -q --detach agent/main || exit 2
}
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
  printf '%s\n' "$answer" | ( cd "$CO" && ulimit -t 300 && ulimit -f 200000 && env HOME="$W/home" PATH="$BIN:$PATH" FAKE_BIN="$BIN" FAKE_TMP="$W/tmp" STATE="$STATE" \
    GITHUB_DIR="$GITHUB_DIR" GIT_SSH_COMMAND="$BIN/ssh" GIT_SSH_VARIANT=simple GIT_CONFIG_NOSYSTEM=1 "$@" sh ci/package/release.sh ) > "$T/out" 2>&1 9> "$STATE/held"
  RC=$?
}
# after_tag [NAME=VALUE...]: build-mac.sh in the checkout release.sh left; sets RC; what it printed is in $T/out.
after_tag() {
  : > "$STATE/events"
  rm -rf "${W:?}/home/procession-archives/$TODAY/mac-build"
  ( cd "$CO" && ulimit -t 300 && ulimit -f 200000 && env HOME="$W/home" PATH="$BIN:$PATH" FAKE_BIN="$BIN" FAKE_TMP="$W/tmp" STATE="$STATE" \
    GITHUB_DIR="$GITHUB_DIR" GIT_CONFIG_NOSYSTEM=1 "$@" sh ci/package/build-mac.sh ) > "$T/out" 2>&1 < /dev/null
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

# -- a fault the compiler shows ------------------------------------------------------------------------------------------------
P=a_fault_a_macs_compiler_shows_stops_the_run_before_any_tag
for fault in package test; do
  world
  run "$TODAY" FAIL_COMPILE=$fault
  same "$P: $fault: the run stops" "$RC" 1
  same "$P: $fault: GitHub's main is not moved" "$(there refs/heads/main)" "$OLD"
  same "$P: $fault: no tag, here or on GitHub" "$(here_tags)$(there_tags)" ""
  same "$P: $fault: main here is not moved" "$(git -C "$CO" rev-parse main)" "$OLD"
  hasnot "$P: $fault: no dry run is started" "the dry run of"
  case $fault in
    package)
      has "$P: it names what failed" "what failed: package.sh: == swift build -c release --product preserve-app"
      has "$P: the compiler's error with file and line" "| mac/apps/Sources/PreserveApp/Window.swift:12:7: error:" ;;
    test)
      has "$P: it names what failed" "what failed: the test programs of the workspace"
      has "$P: the compiler's error with file and line" "|   --> crates/p-reserve/src/mac_only.rs:41:9" ;;
  esac
done
same "$P: the last line is the log's path" "$(tail -n 1 "$T/out" | sed 's|release-[0-9-]*\.log$|X|')" "log: $W/home/procession-archives/release-logs/X"
# With --message-format=json cargo writes the errors into the file package.sh reads its artifacts from, and none to the screen.
if grep -q -- '--message-format=json-render-diagnostics' "$ROOT/ci/package/package.sh"; then
  ok "$P: package.sh has cargo show a compile error"
else
  bad "$P: package.sh has cargo show a compile error"
fi

# -- the dry run and the typed name ----------------------------------------------------------------------------------------------
P=a_release_tag_is_pushed_only_after_a_green_dry_run_of_that_commit_and_the_typed_tag_name
world
# A green dry run of the commit before this one, and today's name taken by it.
echo "7 workflow_dispatch $OLD main completed success" > "$STATE/runs"
echo "7 push $OLD $TODAY completed success" >> "$STATE/runs"
git -C "$CO" tag "$TODAY" "$OLD" && git -C "$CO" push -q "$GITHUB_DIR" "refs/tags/$TODAY" || exit 2
TAG=$TODAY-2
for result in failure cancelled; do
  echo "$result" > "$STATE/dry-result"
  run "$TAG"
  same "$P: a $result dry run stops the run" "$RC" 1
  same "$P: after a $result dry run no tag of the commit" "$(here_tags)$(there_tags)" "$TODAY $TODAY "
  has "$P: $result: the run's address" "https://github.com/example/things/actions/runs/"
  has "$P: $result: the end of the failing job's log" "| build-x86_64-linux	tests	the last line of the failing job"
done
echo success > "$STATE/dry-result"
run "$TODAY"
same "$P: another name than the tag's stops the run" "$RC" 1
same "$P: and pushes no tag" "$(here_tags)$(there_tags)" "$TODAY $TODAY "
has "$P: the name asked for is the next free one" "type the tag, $TAG, and press return"
same "main is pushed by then" "$(there refs/heads/main)" "$NEW"
run ""
same "$P: no answer stops the run" "$RC" 1
same "$P: and pushes no tag" "$(there_tags)" "$TODAY "
has "a second run says already for the compile" "step 2: already compiled"
has "and for main" "step 4: already: GitHub's main is the candidate"
has "and for the green dry run" "step 5: already green for this commit"
same "and starts no other" "$(grep -c -e '^dispatch' -e '^cargo' -e '^package.sh' -e '^mac-test' "$STATE/events")" 0

# From the start in a new world, to see the order within one run.
world
printf '#!/bin/sh\nwhile read -r _ _ ref; do echo "pushed $ref" >> "$STATE/events"; done\n' > "$GITHUB_DIR/hooks/post-receive"
chmod 0755 "$GITHUB_DIR/hooks/post-receive"
run "$TODAY"
same "the release goes through" "$RC" 0
same "$P: the order: compile, the Mac's tests, main, dry run, its green end, then the tag" \
  "$(grep -e '^package.sh' -e '^mac-test' -e '^pushed' -e '^dispatch' -e '^ended workflow_dispatch' "$STATE/events" \
    | sed -e 's/^package.sh .*/compiled/' -e "s/^\(mac-test .*\) $NEW\$/\1/" | tr '\n' ';')" \
  "compiled;mac-test test;mac-test release-script-test;pushed refs/heads/main;dispatch $NEW;ended workflow_dispatch $NEW success;pushed refs/tags/$TODAY;"
same "the tag on GitHub is the candidate" "$(there "refs/tags/$TODAY")" "$NEW"
has "the line for the mayor" "send these to the mayor (a site pins them; they are no secret):"
has "the archive's line of SHA256SUMS" "0000000000000000000000000000000000000000000000000000000000000007  procession-$(echo "$NEW" | cut -c 1-12)-x86_64-linux.tar.gz"
has "the asset's address" "https://github.com/example/things/releases/download/$TODAY/procession-"
has "a_release_publishes_the_archive_its_dry_run_built_tested_and_attested: the question names the dry run whose archive the tag's run publishes" \
  "builds nothing: it takes the Linux archive and the wheel of the dry run https://github.com/example/things/actions/runs/101,"
has "a_release_publishes_the_archive_its_dry_run_built_tested_and_attested: the last lines name the dry run the release came from" \
  "built, tested and attested by the dry run https://github.com/example/things/actions/runs/101; the tag's run only published it"
has "every step with its time" "step 7: the release $TODAY is published with its three assets ("
has "the Mac's tests with their time" "step 3: green ("
same "ready for build-mac.sh: main is checked out" "$(git -C "$CO" symbolic-ref --short HEAD)" main
same "ready for build-mac.sh: one release tag on it" "$(git -C "$CO" tag --points-at HEAD)" "$TODAY"
has "and it says so" "    sh ci/package/build-mac.sh"
same "the log does not keep the team's id" "$(cat "$W"/home/procession-archives/release-logs/*.log | grep -c TEAM123456)" 0
[ -d "$W/home/procession-archives/$TODAY/target" ] && ok "the build tree stays for build-mac.sh" || bad "the build tree stays for build-mac.sh"
run ""
same "a run after the release asks nothing and succeeds" "$RC" 0
has "it says already for the release" "the release: already published"
same "it pushes and starts nothing" "$(grep -c . "$STATE/events")" 0
# build-mac.sh after the tag. package.sh is made to fail, so that it ends right after the step of the tests.
after_tag FAIL_COMPILE=package
has "build-mac.sh does not run the tests again that release.sh recorded green" "the workspace tests are not run again"
same "it runs no test and goes on to the archive" "$(grep -c '^cargo test' "$STATE/events") $(grep -c '^package.sh' "$STATE/events")" "0 1"
rm -f "$W/home/procession-archives/before-tag/$NEW-tests"
after_tag FAIL_COMPILE=package
same "without that record it runs them" "$(grep -c '^cargo test' "$STATE/events")" 1

# -- the Mac's tests --------------------------------------------------------------------------------------------------------
test_limit=$(sed -n 's/^TEST_LIMIT=\([0-9]*\)$/\1/p' "$ROOT/ci/package/release.sh")
tested() { grep -c '^mac-test' "$STATE/events"; }
P=a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on
world
run "$TODAY" FAIL_TEST=test
same "$P: the run reaches the push of main and the tag" "$RC $(there refs/heads/main) $(there "refs/tags/$TODAY")" "0 $NEW $NEW"
same "$P: every step runs" "$(grep '^mac-test' "$STATE/events" | tr '\n' ';')" "mac-test test $NEW;mac-test release-script-test $NEW;"
record=$W/home/procession-archives/before-tag/$NEW-tests
same "$P: the record names the red test" "$(sed -n 's/^red, reported: \(test: the_mac_part::holds\), log .*/\1/p' "$record")" "test: the_mac_part::holds"
has "$P: the head line says it does not stop the release" "RED, REPORTED, and they do not stop this release"
same "$P: the question shows it, before the typed name is asked for" \
  "$(awk '/RED, REPORTED in step 3, and they do not stop this release:/ { shown = NR } /type the tag/ { asked = NR } END { r = (shown && asked && shown < asked) ? "shown" : "not shown"; print r }' "$T/out")" shown
has "$P: the last lines for the mayor have it" "tests that were red and reported in step 3, not stopping this release (send these too):"

P=a_red_test_of_the_gates_list_stops_before_anything_is_pushed
world
run "$TODAY" FAIL_TEST=release-script-test
same "$P: the run stops" "$RC" 1
same "$P: GitHub's main is not moved" "$(there refs/heads/main)" "$OLD"
same "$P: no tag, here or on GitHub" "$(here_tags)$(there_tags)" ""
same "$P: main here is not moved" "$(git -C "$CO" rev-parse main)" "$OLD"
hasnot "$P: no dry run is started" "the dry run of"
has "$P: the STOP names the failing test" \
  "STOP: the tests of this Mac are red where the gate's list names them: release-script-test: the_mac_part::holds, log $W/home/procession-archives/release-logs/release-"
log=$(sed -n 's/^STOP: .*, log \(.*release-script-test\.log\)\. No tag.*/\1/p' "$T/out")
same "$P: and that log is there" "$(grep -c FAILED "$log" 2> /dev/null)" 1
same "$P: every step runs, in a clone at the candidate" "$(grep '^mac-test' "$STATE/events" | tr '\n' ';')" \
  "mac-test test $NEW;mac-test release-script-test $NEW;"
left=$(ls -d "$W/tmp"/rt.* "$W/home/procession-archives/$TODAY/mac-test" 2> /dev/null)
same "the tests' clone and temporary directory are gone, the build tree stays" \
  "$left$([ -d "$W/home/procession-archives/$TODAY/target" ] && echo tree)" tree
echo 1 > "$STATE/hang-release-script-test"
run "$TODAY"
same "$P: a red run is no record: the next one tests again" "$(tested)" 2
same "$P: a step of the list that does not end is red" "$RC $(there refs/heads/main)" "1 $OLD"
has "$P: and the STOP says so" "release-script-test did not end within $test_limit s"
nothing_left "$P: nothing the step started is left" 1
run ""
same "the tests green, the run goes on to the question" "$(there refs/heads/main) $(tested)" "$NEW 2"
same "a step that did not run is listed after the tests and again before the question" \
  "$(grep -c '^      reserve-engine SKIPPED: restic is not on the PATH$' "$T/out")" 2
run ""
has "a second run says already for the same commit with a green record" "step 3: already green on this Mac for this commit"
same "and runs no test" "$(tested)" 0
echo newer > "$CO/newer" && git -C "$CO" add newer && git -C "$CO" commit -qm newer && git -C "$CO" branch -f agent/main HEAD || exit 2
run "" FAIL_TEST=release-script-test
same "$P: another commit is not already: its tests run, and a red one stops before the push" \
  "$(tested) $RC $(there refs/heads/main)" "2 1 $NEW"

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

# Only a green dry run on main with its artifact of the commit is taken; any other is not.
world
echo "7 workflow_dispatch $NEW main completed success" > "$STATE/runs"
echo 7 > "$STATE/artifact-gone"
run "$TODAY"
same "$P: a green dry run whose artifact is gone is not taken: a new one is started and the release goes through" \
  "$RC $(grep -c '^dispatch' "$STATE/events") $(grep -c '^ended workflow_dispatch' "$STATE/events")" "0 1 1"
has "$P: and it says why" "has no artifact of this commit any more (kept 7 days): not taken"
world
echo "7 workflow_dispatch $NEW feature completed success" > "$STATE/runs"
run "$TODAY"
same "$P: a green dry run on another branch is not taken" "$RC $(grep -c '^dispatch' "$STATE/events")" "0 1"
world
echo "7 workflow_dispatch $NEW main completed success" > "$STATE/runs"
run "$TODAY"
same "$P: a green dry run with its artifact is taken as it is" "$RC $(grep -c '^dispatch' "$STATE/events")" "0 0"
has "$P: and is named" "already green for this commit, with its artifact: https://github.com/example/things/actions/runs/7"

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
echo 1 > "$STATE/hang-ssh"
run "$TODAY"
same "$P: git's read that hangs ends the run" "$RC $(there refs/heads/main)" "1 $OLD"
has "$P: and says that it ended it" "no answer within $call_limit s: git was ended"
nothing_left "$P: nothing git started is left" 1

world
echo failure > "$STATE/dry-result"
echo 1 > "$STATE/hang-state"
echo 1 > "$STATE/hang-log"
run "$TODAY"
has "$P: a read of the run that hangs is asked again, and says so" \
  "GitHub did not say how the run is (no answer within $read_limit s: gh was ended); asked again"
has "$P: a log that hangs is given up" \
  "the failing job's log could not be had (no answer within $call_limit s: gh was ended). This command fetches it"
kept=$(ls "$W"/home/procession-archives/release-logs/release-*.log | sed 's/\.log$//')-run-101-failed.log
has "$P: the command for it, complete" "       gh run view 101 --repo example/things --log-failed > '$kept'"
has "$P: the STOP names the failed job and step without the log" \
  'STOP: the dry run ended with failure, job build-x86_64-linux, step "Clone, fetch, tests": https://github.com/example/things/actions/runs/101. No tag'
nothing_left "$P: nothing gh started is left" 2
same "$P: and no tag" "$(there_tags)" ""

world
echo failure > "$STATE/dry-result"
echo 1 > "$STATE/fail-jobs"
echo 1 > "$STATE/fail-log"
run "$TODAY"
has "a failed read of the jobs is asked again" "the jobs of the run could not be read (Get "
has "a log that fails: one line says so" "the failing job's log could not be had (Get \"https://api.github.com/...\": read: operation timed out)."
has "a log that fails: the STOP names job and step" 'ended with failure, job build-x86_64-linux, step "Clone, fetch, tests": '
same "a log that fails: no file passes for it" "$(ls "$W"/home/procession-archives/release-logs/ | grep -c failed)" 0
run "$TODAY"
set -- "$W"/home/procession-archives/release-logs/*-failed.log
has "a log that can be had is kept beside the run's log and named" "the whole of it, to send to the mayor: $1"
same "and is the whole of it" "$(grep -c 'line of the failing job' "$1")" 2

# -- what it refuses ----------------------------------------------------------------------------------------------------------------
world
run "$TODAY" CLAUDECODE=1
same "an agent session is refused" "$RC $(there refs/heads/main)" "2 $OLD"
echo changed >> "$CO/more"
run "$TODAY"
same "a changed file stops the run" "$RC $(there refs/heads/main)" "1 $OLD"
has "and is named" "|  M more"

[ "$FAILED" = 0 ] && echo "all release.sh tests passed"
exit "$FAILED"
