#!/bin/sh
# Tests of what can be tested without Apple's `container` tool and without Linux:
#   sh ci/linux/tests/run-tests.sh
# 1. `sh -n` on every script of ci/linux.
# 2. The helpers of lib.sh (the result line, the names, the record of the steps).
# 3. inside/step.sh and inside/clone-bundle.sh, which have nothing special to the container: the bundle is made from a
#    checkout and from a LINKED WORK TREE of it (whose .git is a file), and cloned the way the prepare step does.
# 4. run.sh's own flow against tests/fake-container.sh, a stand-in that runs no container: which step runs after which, what a
#    failure stops, what the exit code is, what is deleted, and that the checkout is not changed.
# Also ci/package/package.sh's guard against test features, its own function on hand-written cargo message lines.
# WHAT THIS DOES NOT TEST: anything of the real tool, the image, or any step inside Linux. See README.md, "NEVER RUN".
# It writes only under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
CI=$(cd "$HERE/.." && pwd)
. "$CI/lib.sh"

T=$(mktemp -d "${TMPDIR:-/tmp}/ci-linux-tests.XXXXXX") || { echo "STOP: cannot make a directory under ${TMPDIR:-/tmp}"; exit 2; }
trap 'rm -rf "$T"' EXIT
FAILED=0
COUNT=0
ok() { COUNT=$((COUNT + 1)); echo "PASS: $*"; }
bad() { COUNT=$((COUNT + 1)); FAILED=1; echo "FAIL: $*"; }
# check WHAT COMMAND...: the command must succeed.
check() { what=$1; shift; if "$@" >"$T/last.out" 2>&1; then ok "$what"; else bad "$what"; sed 's/^/    | /' "$T/last.out"; fi; }
# refuse WHAT COMMAND...: the command must fail.
refuse() { what=$1; shift; if "$@" >"$T/last.out" 2>&1; then bad "$what (it succeeded)"; sed 's/^/    | /' "$T/last.out"; else ok "$what"; fi; }
# same WHAT GOT WANT
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
# has WHAT FILE TEXT: the file has a line containing the text.
has() { if grep -qF -- "$3" "$2" 2>/dev/null; then ok "$1"; else bad "$1: '$3' is not in $2"; [ -f "$2" ] && sed 's/^/    | /' "$2"; fi; }
hasnot() { if grep -qF -- "$3" "$2" 2>/dev/null; then bad "$1: '$3' is in $2"; else ok "$1"; fi; }

# -- 1. syntax ------------------------------------------------------------------------------------------------------------
echo "== sh -n"
for f in "$CI"/*.sh "$CI"/inside/*.sh "$CI"/tests/*.sh; do
  check "sh -n ${f#"$CI"/}" sh -n "$f"
done

# -- 2. lib.sh ------------------------------------------------------------------------------------------------------------
echo "== lib.sh"
printf 'some output\n\nCI-LINUX-RESULT step=demo rc=0\n' > "$T/r0"
same "result_rc reads 0" "$(result_rc "$T/r0" demo)" 0
printf 'x\nCI-LINUX-RESULT step=demo rc=101\n\n  \n' > "$T/r1"
same "result_rc reads 101, empty lines after it do not matter" "$(result_rc "$T/r1" demo)" 101
printf 'x\nCI-LINUX-RESULT step=demo rc=0\r\n' > "$T/r2"
same "result_rc takes a line that ends with a carriage return" "$(result_rc "$T/r2" demo)" 0
printf 'CI-LINUX-RESULT step=demo rc=0\nmore output after it\n' > "$T/r3"
refuse "result_rc refuses a result line that is not the last line" result_rc "$T/r3" demo
refuse "result_rc refuses the result line of another step" result_rc "$T/r0" other
printf 'x\nCI-LINUX-RESULT step=demo rc=\n' > "$T/r4"
refuse "result_rc refuses a result line without a number" result_rc "$T/r4" demo
printf 'x\nCI-LINUX-RESULT step=demo rc=0 and more\n' > "$T/r5"
refuse "result_rc refuses a result line with more after the number" result_rc "$T/r5" demo
: > "$T/r6"
refuse "result_rc refuses an empty log" result_rc "$T/r6" demo
refuse "result_rc refuses a log that is not there" result_rc "$T/no-such-file" demo

check "valid_rust_version 1.97.0" valid_rust_version 1.97.0
for v in stable 1.97 1.97.0.1 1..0 .1.2 1.2. "" 1.97.0-beta; do refuse "valid_rust_version refuses '$v'" valid_rust_version "$v"; done
check "valid_count 8" valid_count 8
for v in 0 08 -1 "" 4x; do refuse "valid_count refuses '$v'" valid_count "$v"; done
for v in 8g 60G 2048M 1024; do check "valid_size $v" valid_size "$v"; done
for v in g 0g 8gb "" 8.5g; do refuse "valid_size refuses '$v'" valid_size "$v"; done

printf 'FROM a\n' > "$T/cf1"; printf 'FROM b\n' > "$T/cf2"
TAG1=$(image_tag 1.97.0 "$T/cf1"); TAG2=$(image_tag 1.97.0 "$T/cf2"); TAG3=$(image_tag 1.91.0 "$T/cf1")
case "$TAG1" in procession-linux-ci:rust-1.97.0-c[0-9]*) ok "image_tag names the Rust version and a checksum: $TAG1" ;; *) bad "image_tag: $TAG1" ;; esac
[ "$TAG1" != "$TAG2" ] && ok "another Containerfile gives another image name" || bad "two Containerfiles, one image name"
[ "$TAG1" != "$TAG3" ] && ok "another Rust version gives another image name" || bad "two Rust versions, one image name"
same "the same Containerfile gives the same name again" "$(image_tag 1.97.0 "$T/cf1")" "$TAG1"

TABLE=$T/steps.tsv; : > "$TABLE"
record_step "$TABLE" one PASS "exit code 0" /log/1
record_step "$TABLE" two PASS "exit code 0" /log/2
check "all_passed: two steps, both PASS" all_passed "$TABLE" one two
refuse "all_passed: a step that was expected and has no line is not a pass" all_passed "$TABLE" one two three
record_step "$TABLE" three NOT-RUN "two did not pass" /log/3
refuse "all_passed: NOT-RUN is not a pass" all_passed "$TABLE" one two three
same "status_of" "$(status_of "$TABLE" three)" NOT-RUN
: > "$T/empty.tsv"
refuse "all_passed: an expected step and an empty table" all_passed "$T/empty.tsv" one
refuse "all_passed: no table" all_passed "$T/no-table" one
refuse "only_skipped: NOT-RUN is not a skip" only_skipped "$TABLE" one two three
: > "$T/skip.tsv"
record_step "$T/skip.tsv" one PASS "exit code 0" /log/1
refuse "only_skipped: every step PASS is no skip" only_skipped "$T/skip.tsv" one
record_step "$T/skip.tsv" two SKIP "the tests skipped themselves" /log/2
refuse "all_passed: SKIP is not a pass" all_passed "$T/skip.tsv" one two
check "only_skipped: PASS and SKIP" only_skipped "$T/skip.tsv" one two
printf 'x\nCI-LINUX-SKIP linux_rt: needs CAP_SYS_NICE\nCI-LINUX-SKIP second\n' > "$T/skipmark"
same "skip_reason reads the first skip line" "$(skip_reason "$T/skipmark")" "linux_rt: needs CAP_SYS_NICE"
same "skip_reason of a log without one is empty" "$(skip_reason "$T/r0")" ""
printf -- '---- fifo_thread_on_housekeeping_cpu_is_moved stdout ----\nSKIPPED: needs CAP_SYS_NICE\ntest not_skipped ... ok\n' > "$T/rtlog"
same "usher_rt_skips reads linux_rt's skip reason (inside/common.sh)" "$( . "$CI/inside/common.sh"; usher_rt_skips "$T/rtlog")" "needs CAP_SYS_NICE"
printf 'skipped: needs two online CPUs\n' > "$T/rtlog-old"
same "usher_rt_skips reads the old lowercase form too" "$( . "$CI/inside/common.sh"; usher_rt_skips "$T/rtlog-old")" "needs two online CPUs"
print_steps "$TABLE" > "$T/printed"
has "print_steps says why a step was not run" "$T/printed" "(two did not pass)"

printf 'test a ... ok\nSKIPPED: no captures\ntest b_or_is_skipped ... ok\n' > "$T/skiplog"
same "skipped_lines finds the SKIPPED line and not a test's name in small letters" "$(skipped_lines "$T/skiplog")" "2:SKIPPED: no captures"
show_file "exit code 3" "$T/r6" > "$T/shown"
has "show_file says so when a step printed nothing" "$T/shown" "(it printed nothing)"
has "show_file says how the step ended" "$T/shown" "ended with: exit code 3"

# -- 3. step.sh and the bundle ------------------------------------------------------------------------------------------
echo "== inside/step.sh"
sh "$CI/inside/step.sh" demo sh -c 'printf "to stdout, no newline"; echo "to stderr" >&2; exit 7' > "$T/step.log" 2>"$T/step.err"
same "step.sh exits with the command's exit code" "$?" 7
same "step.sh ends the output with the result line, although the command's last line had no newline" "$(result_rc "$T/step.log" demo)" 7
has "step.sh joins standard error to standard output" "$T/step.log" "to stderr"
same "step.sh writes nothing to standard error itself" "$(wc -c < "$T/step.err" | tr -d ' ')" 0
refuse "step.sh without a command is refused" sh "$CI/inside/step.sh" demo

echo "== the commit as a bundle, from a checkout and from a linked work tree"
g() { git -c user.name=test -c user.email=test@example.invalid -c init.defaultBranch=main -c commit.gpgsign=false "$@"; }
REPO=$T/repo
NEEDED="Cargo.lock Cargo.toml
crates/p-age/proposals/admin-group-check/check-administrators.sh
crates/p-age/proposals/admin-group-check/undo-administrators.sh
crates/p-age/proposals/admin-group-check/common.sh
crates/p-robe/proposals/stage1/a1-prepare.sh
crates/p-robe/proposals/stage1/a2-check-rule.sh
crates/p-robe/proposals/stage1/a3-run-cross.sh
crates/p-robe/proposals/stage1/undo.sh
crates/p-robe/proposals/stage1/b-common.sh
crates/p-act/proposals/clippy-sets.sh
ci/clippy-sets.txt
ci/package/package.sh"
g init -q "$REPO"
for f in $NEEDED; do mkdir -p "$REPO/$(dirname "$f")"; echo "stands for $f" > "$REPO/$f"; done
echo /target > "$REPO/.gitignore"
g -C "$REPO" add -A && g -C "$REPO" commit -q -m first
# A build product that is ignored, and a file nobody added: neither may reach the clone.
mkdir "$REPO/target"; echo big > "$REPO/target/product"; echo stray > "$REPO/stray.txt"
checkout_state "$REPO"
same "checkout_state: no tracked file differs" "$DIRTY" 0
same "checkout_state: one untracked file (the ignored target/ is not counted)" "$UNTRACKED" 1
REPO_COMMIT=$COMMIT
check "stage_bundle from the checkout" stage_bundle "$REPO" "$T/repo.bundle"
mkdir "$T/clone1"
check "clone-bundle.sh makes the clone at the commit" sh "$CI/inside/clone-bundle.sh" "$T/repo.bundle" "$T/clone1" "$REPO_COMMIT"
[ -d "$T/clone1/.git" ] && ok "the clone's .git is a directory" || bad "the clone's .git is not a directory"
[ -f "$T/clone1/Cargo.lock" ] && ok "the clone has the committed files" || bad "the clone has no Cargo.lock"
{ [ ! -e "$T/clone1/target" ] && [ ! -e "$T/clone1/stray.txt" ]; } && ok "target/ and the untracked file are not in the clone" || bad "something uncommitted reached the clone"

# The linked work tree: its .git is a file, its HEAD is its own (a second commit the first checkout does not have checked out).
g -C "$REPO" worktree add -q -b side "$T/linked" >/dev/null 2>&1
echo more > "$T/linked/second.txt"; g -C "$T/linked" add second.txt; g -C "$T/linked" commit -q -m second
[ -f "$T/linked/.git" ] && ok "the linked work tree's .git is a file (the case the workspace's scripts refuse)" || bad "the linked work tree's .git is not a file"
check "checkout_state succeeds where nothing differs and nothing is untracked" checkout_state "$T/linked"
checkout_state "$T/linked"
same "checkout_state: nothing untracked there" "$UNTRACKED" 0
LINKED_COMMIT=$COMMIT
[ "$LINKED_COMMIT" != "$REPO_COMMIT" ] && ok "the linked work tree is at its own commit" || bad "the linked work tree is at the first commit"
check "stage_bundle from the linked work tree" stage_bundle "$T/linked" "$T/linked.bundle"
mkdir "$T/clone2"
check "clone-bundle.sh makes the clone at the linked work tree's commit" sh "$CI/inside/clone-bundle.sh" "$T/linked.bundle" "$T/clone2" "$LINKED_COMMIT"
[ -d "$T/clone2/.git" ] && [ -f "$T/clone2/second.txt" ] && ok "that clone has a .git directory and the second commit's file" || bad "the clone of the linked work tree is not right"

mkdir "$T/clone3"
refuse "clone-bundle.sh stops if the clone is not at the commit it was told" sh "$CI/inside/clone-bundle.sh" "$T/repo.bundle" "$T/clone3" "$LINKED_COMMIT"
has "and says both commits" "$T/last.out" "STOP: the clone is at $REPO_COMMIT"
refuse "clone-bundle.sh stops if the directory is not empty" sh "$CI/inside/clone-bundle.sh" "$T/repo.bundle" "$T/clone1" "$REPO_COMMIT"
has "and says so" "$T/last.out" "is not empty"
mkdir "$T/clone4"; echo "not a bundle" > "$T/not.bundle"
refuse "clone-bundle.sh stops on a file that is not a bundle" sh "$CI/inside/clone-bundle.sh" "$T/not.bundle" "$T/clone4" "$REPO_COMMIT"
has "and prints what git said, with the exit code" "$T/last.out" "exit code:"
mkdir "$T/clone5"
refuse "clone-bundle.sh refuses an abbreviated commit" sh "$CI/inside/clone-bundle.sh" "$T/repo.bundle" "$T/clone5" "${REPO_COMMIT%????????????????????}"
echo changed >> "$REPO/Cargo.toml"
checkout_state "$REPO"
same "checkout_state: one tracked file differs" "$DIRTY" 1
g -C "$REPO" checkout -q -- Cargo.toml

# -- 4. run.sh against the stand-in --------------------------------------------------------------------------------------
echo "== run.sh against the stand-in (no container runs)"
BIN=$T/bin; mkdir "$BIN"
printf '#!/bin/sh\nexec sh "%s/tests/fake-container.sh" "$@"\n' "$CI" > "$BIN/container-stand-in"
chmod 0755 "$BIN/container-stand-in"
N=0
# (--cpus is always given here: the default reads `sysctl -n hw.ncpu`, which a sandboxed shell may be denied. The default itself
# is therefore not exercised by these tests.)
# drive NAME [VAR=VALUE...] -- [RUN.SH ARGUMENTS...]: one run of run.sh against a fresh stand-in. Sets RC, OUTDIR, STATE, SCREEN.
drive() {
  N=$((N + 1)); label=$1; shift
  STATE=$T/state$N; OUTDIR=$T/out$N; SCREEN=$T/screen$N; mkdir "$STATE"
  vars=
  while [ "$1" != -- ]; do vars="$vars $1"; shift; done
  shift
  # shellcheck disable=SC2086
  env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" $vars sh "$CI/run.sh" --cpus 4 --out "$OUTDIR" "$@" > "$SCREEN" 2>&1
  RC=$?
  echo "-- $label: exit code $RC"
}
state_of() { status_of "$OUTDIR/steps.tsv" "$1"; }
before() { g -C "$REPO" status --porcelain --ignored; find "$REPO" -type f ! -path '*/.git/*' | sort; }

before > "$T/before"
drive "every step passes" -- "$REPO"
same "exit code 0 when every step passed" "$RC" 0
has "RESULT.txt says PASSED" "$OUTDIR/RESULT.txt" "RESULT: PASSED"
has "RESULT.txt has the commit" "$OUTDIR/RESULT.txt" "commit:        $REPO_COMMIT"
has "RESULT.txt has the architecture the prepare step wrote" "$OUTDIR/RESULT.txt" "architecture=aarch64"
has "RESULT.txt says that the earlier runs were on x86-64" "$OUTDIR/RESULT.txt" "x86-64"
has "RESULT.txt names the image" "$OUTDIR/RESULT.txt" "image:         procession-linux-ci:rust-1.97.0-c"
has "RESULT.txt counts the untracked file that was not tested" "$OUTDIR/RESULT.txt" "untracked:     1 file(s)"
has "RESULT.txt holds the logs whole" "$OUTDIR/RESULT.txt" "==================== test-umask-077: PASS"
STEPS="image start copy-in unpack prepare fetch test-umask-022 test-umask-002 test-umask-077 clippy clippy-sets pact-guard probe-test-verbs player-service reserve-engine admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt collect copy-out cleanup"
same "the steps, in order" "$(awk -F '\t' '{ printf "%s ", $1 }' "$OUTDIR/steps.tsv")" "$STEPS "
[ ! -e "$STATE/container" ] && [ ! -e "$STATE/volume" ] && ok "the container and the volume were deleted" || bad "the container or the volume is still there"
[ ! -e "$OUTDIR/stage" ] && ok "the staging directory was removed" || bad "the staging directory is still there"
[ -s "$OUTDIR/results.tar" ] && ok "the packed file from the container is in the result directory" || bad "no results.tar"
tar -tf "$STATE/in.tar" > "$T/in.list" 2>&1
has "what was copied in holds the bundle" "$T/in.list" "head.bundle"
has "what was copied in holds the steps' scripts" "$T/in.list" "inside/step.sh"
hasnot "what was copied in holds no Apple metadata file" "$T/in.list" "._"
has "the test run was asked for with umask 077" "$STATE/calls" "user-step.sh test 077"
has "clippy per feature set is its own step, after the workspace's clippy" "$STATE/calls" "step.sh clippy-sets sh /ci/inside/user-step.sh clippy-sets"
same "step_script: clippy-sets" "$(step_script clippy-sets)" "user-step.sh clippy-sets"
has "player service is its own step, after probe-test-verbs" "$STATE/calls" "step.sh player-service sh /ci/inside/user-step.sh player-service"
has "and it builds p-layer with the feature service-tests" "$CI/inside/user-step.sh" "cargo test -p p-layer --offline --features service-tests"
has "the repository engine is its own step, after player-service" "$STATE/calls" "step.sh reserve-engine sh /ci/inside/user-step.sh reserve-engine"
has "and it builds p-reserve-core and p-reserve with the engine" "$CI/inside/user-step.sh" "cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests"
has "the image is asked to have node: the Containerfile installs nodejs" "$CI/Containerfile" " nodejs "
has "prepare refuses an image without node" "$CI/inside/prepare.sh" "restic cc node; do"
has "the facts say node's version" "$CI/inside/facts.sh" "fact node node --version"
has "the clippy sets are the workspace's own script, not a list kept here" "$CI/inside/user-step.sh" "SETS=crates/p-act/proposals/clippy-sets.sh"
hasnot "no feature set is named in ci/linux's step" "$CI/inside/user-step.sh" "https-client"
has "the container's clippy sets are ci/clippy-sets.txt" "$CI/../../crates/p-act/proposals/clippy-sets.sh" "SETS=ci/clippy-sets.txt"
has "the sweep's clippy sets are the same list" "$CI/../sweep/sweep.sh" "done < ci/clippy-sets.txt"
has "the container was started with --init and the work volume" "$STATE/calls" "--init"
before > "$T/after"
if cmp -s "$T/before" "$T/after"; then ok "the checkout is as it was: no file added, removed or reported changed by git"; else bad "the run changed the checkout"; diff "$T/before" "$T/after" | sed 's/^/    | /'; fi

drive "one test run fails" FAKE_FAIL_STEP=test-umask-002 -- "$REPO"
same "exit code 1 when a step failed" "$RC" 1
has "RESULT.txt says FAILED" "$OUTDIR/RESULT.txt" "RESULT: FAILED"
same "the failed step is FAIL" "$(state_of test-umask-002)" FAIL
same "the test run after it still ran" "$(state_of test-umask-077)" PASS
same "Stage A still ran" "$(state_of stage-a3)" PASS
has "the screen shows the failed step's whole output" "$SCREEN" "| CI-LINUX-RESULT step=test-umask-002 rc=3"
[ ! -e "$STATE/container" ] && ok "the container was deleted after a failure" || bad "the container stayed after a failure"

drive "prepare fails" FAKE_FAIL_STEP=prepare -- "$REPO"
same "exit code 1" "$RC" 1
for s in fetch test-umask-022 clippy admin-check admin-undo syslog stage-a1 stage-a-undo collect copy-out; do same "$s is NOT-RUN after prepare failed" "$(state_of "$s")" NOT-RUN; done
same "cleanup still ran" "$(state_of cleanup)" PASS
has "RESULT.txt says that kernel and architecture are unknown... no: prepare printed them before it failed" "$OUTDIR/RESULT.txt" "architecture=aarch64"

drive "the image does not build" FAKE_FAIL_STEP=image -- "$REPO"
same "exit code 1" "$RC" 1
same "start is NOT-RUN" "$(state_of start)" NOT-RUN
has "RESULT.txt says kernel and architecture are unknown" "$OUTDIR/RESULT.txt" "UNKNOWN: the prepare step did not get as far"
hasnot "no container was started" "$STATE/calls" "run --detach"

drive "a1 fails" FAKE_FAIL_STEP=stage-a1 -- "$REPO"
same "exit code 1" "$RC" 1
same "a2 is NOT-RUN after a1 failed" "$(state_of stage-a2)" NOT-RUN
same "a3 is NOT-RUN after a1 failed" "$(state_of stage-a3)" NOT-RUN
same "the undo of Stage A ran, because a1 was started" "$(state_of stage-a-undo)" PASS
same "collect still ran" "$(state_of collect)" PASS

drive "the syslog proof fails" FAKE_FAIL_STEP=syslog -- "$REPO"
same "a1 is NOT-RUN without a syslog" "$(state_of stage-a1)" NOT-RUN
same "the undo of Stage A is NOT-RUN, because a1 was not started" "$(state_of stage-a-undo)" NOT-RUN
same "exit code 1" "$RC" 1

drive "the administrators' check fails" FAKE_FAIL_STEP=admin-check -- "$REPO"
same "its undo ran all the same" "$(state_of admin-undo)" PASS
same "Stage A ran all the same" "$(state_of stage-a3)" PASS
same "exit code 1" "$RC" 1

drive "a step's output has no result line" FAKE_NO_RESULT=clippy -- "$REPO"
same "exit code 1 although container exec exited 0" "$RC" 1
same "the step is FAIL" "$(state_of clippy)" FAIL
has "and the reason is said" "$OUTDIR/RESULT.txt" "no result line at the end of its output"

drive "a test says SKIPPED and passes" FAKE_SKIPPED=test-umask-022 -- "$REPO"
same "exit code 0: a SKIPPED line without a strict switch is a warning" "$RC" 0
has "RESULT.txt warns of it" "$OUTDIR/RESULT.txt" "WARN: tests that said SKIPPED"
has "and quotes the line" "$OUTDIR/RESULT.txt" "SKIPPED: the stand-in says a test did not run"

drive "linux_rt skips itself" FAKE_SKIP_STEP=usher-linux-rt -- "$REPO"
same "exit code 1: a skipped step is not a pass" "$RC" 1
same "the step is SKIP" "$(state_of usher-linux-rt)" SKIP
has "RESULT.txt says INCOMPLETE" "$OUTDIR/RESULT.txt" "RESULT: INCOMPLETE"
has "RESULT.txt says why" "$OUTDIR/RESULT.txt" "the stand-in's tests skipped themselves"
has "the step ran as root, through root-step.sh" "$STATE/calls" "step.sh usher-linux-rt sh /ci/inside/root-step.sh usher-linux-rt"
same "collect still ran" "$(state_of collect)" PASS
drive "linux_rt skips and fails" FAKE_SKIP_STEP=usher-linux-rt FAKE_FAIL_STEP=usher-linux-rt -- "$REPO"
same "a skip line with a failed command is FAIL" "$(state_of usher-linux-rt)" FAIL
has "RESULT.txt says FAILED" "$OUTDIR/RESULT.txt" "RESULT: FAILED"

drive "--package: the archive step is asked for" -- --package "$REPO"
same "exit code 0" "$RC" 0
same "package runs after the tests and before collect" "$(awk -F '\t' '{ printf "%s ", $1 }' "$OUTDIR/steps.tsv")" "${STEPS%collect copy-out cleanup}package collect copy-out cleanup "
has "the step ran through root-step.sh" "$STATE/calls" "step.sh package sh /ci/inside/root-step.sh package"
drive "--package: the archive step fails" FAKE_FAIL_STEP=package -- --package "$REPO"
same "exit code 1" "$RC" 1
same "collect still ran" "$(state_of collect)" PASS

drive "the copy out fails" FAKE_FAIL_STEP=copy-out -- "$REPO"
same "exit code 1" "$RC" 1
same "copy-out is FAIL" "$(state_of copy-out)" FAIL

drive "--keep" -- --keep "$REPO"
same "exit code 0" "$RC" 0
[ -e "$STATE/container" ] && [ -e "$STATE/volume" ] && ok "--keep leaves the container and the volume" || bad "--keep deleted something"
hasnot "--keep calls no delete" "$STATE/calls" "delete"
has "--keep prints how to delete" "$SCREEN" "container delete --force"

has "--keep prints how to run one step again, with the container's name" "$SCREEN" "--only STEP --container procession-ci-"
has "RESULT.txt has, per step, how the driver started it" "$OUTDIR/RESULT.txt" "sh /ci/inside/step.sh test-umask-077 sh /ci/inside/user-step.sh test 077"
has "RESULT.txt has, per step, the command the step says it ran inside" "$OUTDIR/RESULT.txt" "inside, as root:  the stand-in's command of stage-a2"
has "the prepare step was given the commit and the Rust version" "$STATE/calls" "prepare.sh $REPO_COMMIT 1.97.0"

drive "--only: one step in a kept container" -- --only clippy --container kept-one "$REPO"
same "exit code 0" "$RC" 0
same "the steps: the scripts copied in and unpacked, then the one step" "$(awk -F '\t' '{ printf "%s ", $1 }' "$OUTDIR/steps.tsv")" "copy-in unpack clippy "
has "the step ran in the container that was named" "$STATE/calls" "exec kept-one sh /ci/inside/step.sh clippy sh /ci/inside/user-step.sh clippy"
for word in build "run --detach" "volume create" delete; do hasnot "--only calls no '$word'" "$STATE/calls" "$word"; done
tar -tf "$STATE/in.tar" > "$T/only.list" 2>&1
has "--only copies the scripts in afresh" "$T/only.list" "inside/root-step.sh"
hasnot "--only does not copy a bundle in" "$T/only.list" "head.bundle"
has "RESULT.txt says that this was one step, not a run" "$OUTDIR/RESULT.txt" "THIS IS ONE STEP, clippy"
[ ! -e "$OUTDIR/stage" ] && ok "the staging directory was removed" || bad "the staging directory is still there"
drive "--only: the step fails" FAKE_FAIL_STEP=stage-a2 -- --only stage-a2 --container kept-one "$REPO"
same "exit code 1" "$RC" 1
hasnot "a failed --only deletes nothing" "$STATE/calls" "delete"
echo changed >> "$REPO/Cargo.toml"
drive "--only with changes in the checkout (nothing of it goes in)" -- --only fetch --container kept-one "$REPO"
same "exit code 0: the changes are no reason to refuse" "$RC" 0
g -C "$REPO" checkout -q -- Cargo.toml
drive "--only with a name that is not a step" -- --only image --container kept-one "$REPO"
same "exit code 2" "$RC" 2
has "a STOP line lists the steps" "$SCREEN" "the steps are: prepare fetch"
drive "--only without --container" -- --only clippy "$REPO"
same "exit code 2" "$RC" 2
has "a STOP line says they go together" "$SCREEN" "go together"
for s in $INSIDE_STEPS; do check "step_script knows $s" step_script "$s"; done
refuse "step_script refuses a name that is not a step" step_script cleanup
COMMIT=abc RUST=1.2.3
same "step_script: prepare gets the commit and the Rust version" "$(step_script prepare)" "prepare.sh abc 1.2.3"
same "step_script: a test run gets its umask" "$(step_script test-umask-002)" "user-step.sh test 002"

drive "the services are not started" FAKE_STATUS_DOWN=1 -- "$REPO"
same "exit code 2" "$RC" 2
has "a STOP line says how to start them" "$SCREEN" "container system start"
has "with what the tool printed" "$SCREEN" "| apiserver is not running"
[ ! -e "$OUTDIR" ] && ok "nothing was made: no result directory" || bad "a result directory was made although nothing could run"

echo changed >> "$REPO/Cargo.toml"
drive "tracked files differ from the commit" -- "$REPO"
same "exit code 2" "$RC" 2
has "a STOP line says that only the commit is tested" "$SCREEN" "only the commit is tested"
[ ! -e "$STATE/calls" ] && ok "the tool was not called at all" || bad "the tool was called although the checkout was refused"
drive "the same with --head-only" -- --head-only "$REPO"
same "exit code 0" "$RC" 0
has "RESULT.txt says that the changes were not tested" "$OUTDIR/RESULT.txt" "1 DIFFER FROM THE COMMIT AND WERE NOT TESTED"
g -C "$REPO" checkout -q -- Cargo.toml

drive "a checkout that is not the workspace" -- "$T/clone2/crates"
same "exit code 2 for a directory inside a checkout" "$RC" 2
has "a STOP line names the top" "$SCREEN" "is not its top"
g init -q "$T/other"; echo x > "$T/other/x"; g -C "$T/other" add x; g -C "$T/other" commit -q -m x
drive "a repository without the workspace's files" -- "$T/other"
same "exit code 2" "$RC" 2
has "a STOP line names the missing file" "$SCREEN" "has no Cargo.lock"

mkdir "$T/full"; echo old > "$T/full/RESULT.txt"
STATE=$T/state-full; mkdir "$STATE"
env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" sh "$CI/run.sh" --cpus 4 --out "$T/full" "$REPO" > "$T/screen-full" 2>&1
same "exit code 2 for a result directory that is not empty" "$?" 2
same "the older result is untouched" "$(cat "$T/full/RESULT.txt")" old
env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" sh "$CI/run.sh" --no-such-option > "$T/screen-opt" 2>&1
same "exit code 2 for an unknown option" "$?" 2
env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" sh "$CI/run.sh" --cpus 4 --rust stable "$REPO" > "$T/screen-rust" 2>&1
same "exit code 2 for a Rust version that is a channel name" "$?" 2
has "and the STOP line says what a version looks like" "$T/screen-rust" "three numbers such as 1.97.0"
env FAKE_STATE="$STATE" CONTAINER_BIN="$T/no-such-tool" sh "$CI/run.sh" --cpus 4 "$REPO" > "$T/screen-tool" 2>&1
same "exit code 2 when the tool is not installed" "$?" 2
has "and the STOP line names the tool" "$T/screen-tool" "the container tool is not on the PATH"
check "--help" sh "$CI/run.sh" --help

# -- the package script's guard against test features, its own function on cargo's message lines -----------------------
echo "== package.sh: no test feature in a packaged build"
PKG_SCRIPT=$CI/../package/package.sh
guard() (
  eval "$(grep '^FORBIDDEN_FEATURES=' "$PKG_SCRIPT")"
  eval "$(sed -n '/^features_of_line()/p' "$PKG_SCRIPT")"
  eval "$(sed -n '/^forbidden_in() {/,/^}/p' "$PKG_SCRIPT")"
  forbidden_in "$1"
)
artifact() { printf '{"reason":"compiler-artifact","package_id":"path+file:///w/crates/%s#0.0.0","features":[%s]}\n' "$1" "$2"; }
{ artifact p-layer '"default","service"'; artifact p-act '"formats","service"'; } > "$T/msg-service"
same "player with the feature service passes" "$(guard "$T/msg-service")" ""
{ artifact p-layer '"service","service-tests"'; artifact p-act '"broker-test-support","service"'; } > "$T/msg-tests"
same "player with service-tests is refused, by its own name and through p-act's broker-test-support" \
  "$(guard "$T/msg-tests" | sed 's/.*#0.0.0 //' | sort | tr '\n' ' ')" "broker-test-support service-tests "

echo
if [ "$FAILED" = 0 ]; then echo "ALL PASSED ($COUNT checks). None of them ran a container."; else echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; fi
