# The checks of .github/workflows/release.yml. Sourced by release-test.sh, which has T, ROOT, ok, bad and same.
# They read the file as text and run two of its steps, as the workflow's own bash would, against a stand-in for gh that answers
# from files and records its calls. WHAT THIS DOES NOT TEST: that GitHub takes these calls and answers like this (the paths and
# fields of the Actions API, head_branch of a tag's run, what a skipped job's conclusion is), that the runner honours its labels,
# or anything a Mac does: the first real run on GitHub and on the runner shows those.
#   a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
#   a_release_publishes_only_attestations_made_on_githubs_own_runners
#   a_job_outside_the_allowed_events_refs_and_workflow_never_runs_a_step_on_the_mac  (the workflow's half: the hook on the Mac is the other)
WF=$ROOT/.github/workflows/release.yml
WF_SHA=0123456789abcdef0123456789abcdef01234567

# job_of FILE JOB: the lines of one job. code_of: the same without comment lines.
job_of() { awk -v n="$2" '/^jobs:/ { in_jobs = 1; next } in_jobs && /^  [A-Za-z0-9_-]+:/ { cur = $1 } in_jobs && cur == n ":" { print }' "$1"; }
code_of() { job_of "$@" | grep -v '^ *#'; }
# step_script FILE JOB NAME: the run: block of the step of JOB whose name starts with NAME.
step_script() {
  job_of "$1" "$2" | awk -v n="      - name: $3" '
    /^      - name: / { on = (index($0, n) == 1); inrun = 0; next }
    on && /^        run: \|$/ { inrun = 1; next }
    on && inrun { if ($0 ~ /^          / || $0 == "") { sub(/^          /, ""); print } else inrun = 0 }'
}
# lacks FILE-OF-LINES WORD...: one line for each WORD that is not in the lines.
lacks() { f=$1; shift; for w; do grep -qF -- "$w" "$f" || echo "no '$w'"; done; }
has_any() { f=$1; shift; for w; do ! grep -qF -- "$w" "$f" || echo "has '$w'"; done; }

DRY_IF="    if: github.ref == 'refs/heads/agent/candidate'"

# What is wrong with the file's shape for each property; nothing where it is right.
shape_archive() {
  jobs=$(awk '/^jobs:/ { in_jobs = 1; next } in_jobs && /^  [A-Za-z0-9_-]+:/ { sub(/:$/, "", $1); printf "%s ", $1 }' "$1")
  [ "$jobs" = "build-x86_64-linux build-arm64-darwin publish " ] || { echo "the jobs are not build-x86_64-linux, build-arm64-darwin and publish: $jobs"; return; }
  code_of "$1" publish > "$T/wf-publish"
  code_of "$1" build-x86_64-linux > "$T/wf-linux"
  has_any "$T/wf-publish" docker cargo build-in-container package.sh wheel.sh actions/checkout attest-build-provenance upload-artifact 'needs:' \
    'id-token' 'attestations: write' 'refs/heads/main' | sed 's/^/the tag'"'"'s job /'
  lacks "$T/wf-publish" 'gh run download' 'gh attestation verify' '.head_branch == "agent/candidate"' 'conclusion == "success"' \
    '.head_sha == $sha' 'build-arm64-darwin' 'arm64-darwin' 'attestations: read' 'contents: write' | sed 's/^/the tag'"'"'s job /'
  [ "$(sed -n 's/^    if: //p' "$T/wf-publish")" = "github.event_name == 'push' && startsWith(github.ref, 'refs/tags/release-')" ] \
    || echo "the tag's job does not run for a pushed tag release-* only"
  lacks "$T/wf-linux" 'docker run' 'actions/attest-build-provenance' 'actions/upload-artifact' 'id-token: write' 'attestations: write' | sed 's/^/the Linux job /'
  has_any "$T/wf-linux" 'contents: write' 'gh release' | sed 's/^/the Linux job /'
  code_of "$1" build-arm64-darwin > "$T/wf-mac"
  lacks "$T/wf-mac" 'ci/package/mac-dry-run.sh' 'actions/upload-artifact' 'name: arm64-darwin' | sed 's/^/the Mac job /'
}
shape_attestation() {
  code_of "$1" publish > "$T/wf-publish"
  lacks "$T/wf-publish" '--source-ref refs/heads/agent/candidate' '--source-digest "$GITHUB_SHA"' '--signer-workflow' '--deny-self-hosted-runners' | sed 's/^/the tag'"'"'s job /'
  code_of "$1" build-arm64-darwin > "$T/wf-mac"
  has_any "$T/wf-mac" 'id-token' 'attest' 'secrets.' 'github.token' 'GH_TOKEN' ': write' 'gh release' 'gh attestation' | sed 's/^/the Mac job /'
  [ "$(awk '/^permissions:/' "$1")" = 'permissions: {}' ] || echo "the workflow's default permissions are not none"
}
shape_mac_gate() {
  want_on=$(printf '%s\n' 'on:' '  push:' "    branches: ['agent/candidate']" "    tags: ['release-*']" '  workflow_dispatch: {}')
  [ "$(awk '/^on:/ { on = 1; print; next } /^[a-z]/ { on = 0 } on && !/^ *#/ && NF' "$1")" = "$want_on" ] \
    || echo "the triggers are not exactly a push to agent/candidate, a push of a tag release-* and workflow_dispatch"
  code_of "$1" build-arm64-darwin > "$T/wf-mac"
  for j in build-arm64-darwin build-x86_64-linux; do
    [ "$(job_of "$1" "$j" | sed -n 's/^    if: /    if: /p')" = "$DRY_IF" ] || echo "the job $j does not run on the ref agent/candidate only"
  done
  [ "$(grep -v '^ *#' "$1" | grep -cE '(\[|, )self-hosted')" = 1 ] || echo "self-hosted is not named exactly once, in the Mac job"
  grep -q '^    runs-on: \[self-hosted, macOS, ARM64, procession-mac\]$' "$T/wf-mac" || echo "the Mac job's labels are not the runner's"
  [ "$(awk '/^    permissions:/ { on = 1; next } on && /^      / { print; next } { on = 0 }' "$T/wf-mac")" = '      contents: read' ] \
    || echo "the Mac job's permissions are not contents: read only"
  # Only the two actions the file pins: another one would run its code on the Mac.
  [ "$(sed -n 's/^ *\(- \)\{0,1\}uses: \([^@]*\)@.*/\2/p' "$T/wf-mac" | LC_ALL=C sort | tr '\n' ' ')" = "actions/checkout actions/upload-artifact " ] \
    || echo "the Mac job uses an action besides checkout and upload-artifact"
  grep -q 'pull_request\|workflow_run\|schedule' "$T/wf-mac" && echo "the Mac job names a trigger"
}

W=a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
same "$W: the workflow's dry run builds and attests the Linux files, its Mac job builds the Mac's, and its tag run only verifies and publishes" "$(shape_archive "$WF")" ""
W=a_release_publishes_only_attestations_made_on_githubs_own_runners
same "$W: the Mac job holds nothing that attests, and the tag run verifies with --deny-self-hosted-runners and agent/candidate" "$(shape_attestation "$WF")" ""
W=a_job_outside_the_allowed_events_refs_and_workflow_never_runs_a_step_on_the_mac
same "$W: the workflow starts on a push to agent/candidate, a tag and a dispatch, and gives the Mac job to agent/candidate only, with read permission" "$(shape_mac_gate "$WF")" ""

# -- the tag's steps, run against a stand-in for gh ---------------------------------------------------------------------------
WFD=$T/wf
mkdir "$WFD" "$WFD/bin" || exit 2
cat > "$WFD/bin/gh" <<'FAKE'
#!/bin/sh
echo "$*" >> "$WF_STATE/gh-calls"
case "$1 $2" in
  "api repos/"*)
    case "$2" in
      */workflows/release.yml/runs\?*) cat "$WF_STATE/runs.json" ;;
      */actions/runs/*/jobs\?*) id=${2#*/actions/runs/}; cat "$WF_STATE/jobs-${id%%/*}.json" ;;
      */actions/runs/*/artifacts\?*) id=${2#*/actions/runs/}; cat "$WF_STATE/artifacts-${id%%/*}.json" ;;
      *) exit 99 ;;
    esac ;;
  "run download")
    dir=''
    while [ "$#" -gt 0 ]; do [ "$1" = --dir ] && dir=$2; shift; done
    mkdir -p "$dir" && : > "$dir/downloaded" ;;
  "attestation verify") echo "$*" >> "$WF_STATE/verify-calls"; exit "${VERIFY_RC:-0}" ;;
  *) exit 99 ;;
esac
FAKE
chmod 0755 "$WFD/bin/gh" || exit 2

# wf_runs: lines "id event branch conclusion" on stdin become the runs of the commit.
wf_runs() {
  jq -R -s --arg sha "$WF_SHA" '{workflow_runs: [split("\n")[] | select(length > 0) | split(" ")
    | {id: (.[0] | tonumber), head_sha: $sha, event: .[1], head_branch: .[2], status: "completed", conclusion: .[3],
       path: ".github/workflows/release.yml", html_url: ("https://github.com/example/things/actions/runs/" + .[0]),
       head_repository: {full_name: "example/things"}}]}' > "$WFD/runs.json"
}
# wf_run_of ID LINUX_JOB MAC_JOB LINUX_EXPIRED MAC_EXPIRED: what the run's jobs and artifacts are.
wf_run_of() {
  jq -n --arg l "$2" --arg m "$3" '{jobs: [{name: "build-x86_64-linux", conclusion: $l}, {name: "build-arm64-darwin", conclusion: $m}, {name: "publish", conclusion: "skipped"}]}' > "$WFD/jobs-$1.json"
  jq -n --arg sha "$WF_SHA" --argjson l "$4" --argjson m "$5" '{artifacts: [{name: "x86_64-linux", expired: $l, workflow_run: {head_sha: $sha}}, {name: "arm64-darwin", expired: $m, workflow_run: {head_sha: $sha}}]}' > "$WFD/artifacts-$1.json"
}
# wf_step NAME: runs the step of the tag's job in a clean directory; its output is in $T/out, its exit code in WRC.
wf_step() {
  step_script "$WF" publish "$1" > "$WFD/step.sh"
  [ -s "$WFD/step.sh" ] || { bad "$W: the step '$1' is found"; WRC=99; return; }
  rm -rf "${WFD:?}/work" "${WFD:?}/tmp" "${WFD:?}/gh-calls" "${WFD:?}/verify-calls" "${WFD:?}/env"
  mkdir "$WFD/work" "$WFD/tmp" "$WFD/work/out" || exit 2
  : > "$WFD/env" && : > "$WFD/summary" && : > "$WFD/work/out/procession-0123456789ab-x86_64-linux.tar.gz" && : > "$WFD/work/out/p_ermit-0.1.0+g0123456789ab-cp312-abi3-manylinux_2_41_x86_64.whl" || exit 2
  ( cd "$WFD/work" && PATH="$WFD/bin:$PATH" WF_STATE=$WFD GITHUB_SHA=$WF_SHA GITHUB_REPOSITORY=example/things GITHUB_RUN_ID=1 VERIFY_RC=${VERIFY_RC:-0} \
      RUNNER_TEMP=$WFD/tmp GITHUB_ENV=$WFD/env GITHUB_STEP_SUMMARY=$WFD/summary bash "$WFD/step.sh" ) > "$T/out" 2>&1 < /dev/null
  WRC=$?
}

# The dry run that is taken: of agent/candidate, by push or dispatch, green with both jobs and both artifacts. Each other run
# below fails one condition: the tag's own run, another branch, a red run, a skipped Mac job, an expired Mac artifact.
W=a_release_publishes_the_archive_its_dry_run_built_tested_and_attested
wf_runs <<'RUNS'
11 push release-2026-12-23 success
10 workflow_dispatch main success
9 push agent/candidate failure
8 push agent/candidate success
7 push agent/candidate success
6 push agent/candidate success
5 workflow_dispatch agent/candidate success
RUNS
wf_run_of 8 success skipped false false
wf_run_of 7 success success false true
wf_run_of 6 success success false false
wf_run_of 5 success success false false
wf_step "The green dry run of this commit"
same "$W: the newest run that is green with both jobs and both artifacts is taken, and only its Linux artifact downloaded" \
  "$WRC $(sed -n 's/^DRY_RUN_ID=//p' "$WFD/env") $(grep -c '^run download' "$WFD/gh-calls") $(grep -c '^run download 6 .*--name x86_64-linux' "$WFD/gh-calls")" "0 6 1 1"
wf_runs <<'RUNS'
11 push release-2026-12-23 success
10 workflow_dispatch main success
9 push agent/candidate failure
8 push agent/candidate success
7 push agent/candidate success
RUNS
wf_step "The green dry run of this commit"
same "$W: where no run is whole, nothing is downloaded and the run says no release is published" "$WRC $(grep -c '^run download' "$WFD/gh-calls")" "1 0"
grep -qF 'No release published' "$T/out" && ok "$W: and it says so" || { bad "$W: and it says so"; sed 's/^/    | /' "$T/out"; }

# Both Linux files are verified, each for this repository, this workflow, agent/candidate and the commit, on GitHub's own runners.
W=a_release_publishes_only_attestations_made_on_githubs_own_runners
wf_step "The attestation of both files"
missing=''
n=0
while IFS= read -r line; do
  n=$((n + 1))
  for w in '--repo example/things' '--signer-workflow example/things/.github/workflows/release.yml' '--source-ref refs/heads/agent/candidate' "--source-digest $WF_SHA" '--deny-self-hosted-runners'; do
    case $line in *"$w"*) ;; *) missing="$missing [call $n lacks $w]" ;; esac
  done
done < "$WFD/verify-calls"
same "$W: both files are verified, each with the repository, the workflow, agent/candidate, the commit and --deny-self-hosted-runners" "$WRC $n$missing" "0 2"
VERIFY_RC=1
wf_step "The attestation of both files"
same "$W: a file whose attestation does not verify ends the step with nothing published" "$WRC" 1
VERIFY_RC=0
