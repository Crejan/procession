#!/bin/sh
# Tests of what can be tested without Apple's `container` tool and without a container, on a Mac or on Linux:
#   sh ci/linux/tests/run-tests.sh
# 1. `sh -n` on every script of ci/linux.
# 2. The helpers of lib.sh (the result line, the names, the record of the steps, the cache's key, the limits).
# 3. The scripts of inside/ that have nothing special to the container: step.sh (its limit too), clone-bundle.sh and
#    move-checkout.sh (from a checkout and from a LINKED WORK TREE, whose .git is a file), cache.sh, and the package step's
#    fresh target (common.sh).
# 4. run.sh's own flow against tests/fake-container.sh, a stand-in that runs no container: which step runs after which, what a
#    failure stops, what the exit code is, what is deleted, the cache and its lock, the limits, and that the checkout is not
#    changed.
# The three durable checks are sections of their own: cache_is_never_shared_between_keys,
# cache_is_mounted_by_one_container_at_a_time, release_binaries_never_come_from_the_cache.
# Also ci/package/package.sh's guard against test features, its own function on hand-written cargo message lines, and its
# choice of the release's tag, its own function on a repository made here.
# WHAT THIS DOES NOT TEST: anything of the real tool, the image, or any step inside Linux. See README.md, "NEVER RUN".
# It writes only under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
CI=$(cd "$HERE/.." && pwd)
. "$CI/lib.sh"
. "$CI/../hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
export HANG_GUARD
# step.sh ends every process of the account `builder` with the command it stops: on a machine with such an account, a
# person's, that must not be this test's. No account has this name.
CI_STEP_BUILDER=no-such-account-for-ci-step-tests
export CI_STEP_BUILDER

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
# holds WHAT COMMAND...: the command (a test) is true.
holds() { what=$1; shift; if "$@"; then ok "$what"; else bad "$what"; fi; }
# gone WHAT PATH...: none of the paths exists. present WHAT PATH...: every one does.
gone() { what=$1; shift; for p in "$@"; do if [ -e "$p" ]; then bad "$what: $p is there"; return; fi; done; ok "$what"; }
present() { what=$1; shift; for p in "$@"; do if [ ! -e "$p" ]; then bad "$what: $p is not there"; return; fi; done; ok "$what"; }
# GNU stat first: BSD stat refuses -c and prints nothing, while GNU stat reads -f as "the file system" and prints its
# free blocks before it fails.
mtime() { stat -c %.9Y "$1" 2>/dev/null || stat -f %Fm "$1"; }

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
printf 'running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored\n' > "$T/arlog0"
same "tests_passed: a run of 0 tests counts 0 (the step admin-root fails on it)" "$( . "$CI/inside/common.sh"; tests_passed "$T/arlog0")" 0
printf 'test t1 ... ok\ntest result: ok. 3 passed; 0 failed\ntest result: ok. 2 passed; 0 failed\n' > "$T/arlog5"
same "tests_passed sums the result lines" "$( . "$CI/inside/common.sh"; tests_passed "$T/arlog5")" 5
same "tests_passed of a missing log is 0" "$( . "$CI/inside/common.sh"; tests_passed "$T/no-such-log")" 0
check "test_ok finds a passed test by its whole name" sh -c ". '$CI/inside/common.sh'; test_ok '$T/arlog5' t1"
refuse "test_ok does not take a name that is only part of one" sh -c ". '$CI/inside/common.sh'; test_ok '$T/arlog5' t"
refuse "test_ok does not take a test that failed" sh -c ". '$CI/inside/common.sh'; printf 'test t1 ... FAILED\n' > '$T/arlogf'; test_ok '$T/arlogf' t1"
has "admin-root stops unless the shell cargo runs in is uid 0" "$CI/inside/root-step.sh" "[ \"\$AR_UID\" = 0 ] || stop"
has "admin-root fails when no test ran" "$CI/inside/root-step.sh" "[ \"\$N\" -gt 0 ]"
has "admin-root fails unless the root branch's test passed" "$CI/inside/root-step.sh" 'test_ok "$AR_LOG" "$AR_TEST"'
has "admin-root gives CARGO_HOME and the checkout back to the builder" "$CI/inside/root-step.sh" 'chown -R "$BUILDER:$BUILDER" "$CARGO_HOME_DIR" "$CHECKOUT"'
has "admin-root builds in root's own target" "$CI/inside/root-step.sh" "CARGO_TARGET_DIR=\$ROOT_TARGET \$STRICT_ENV cargo test -p p-age"
check "admin-root: the test it insists on is in the administrators' tests" grep -q "fn with_a_group_configured_the_brokers_own_user_is_dropped_unread_and_nothing_changes" "$CI/../../crates/p-age/tests/administrators.rs"
holds "admin-root has a longer limit than usher-linux-rt" test "$(step_timeout admin-root)" -gt "$(step_timeout usher-linux-rt)"
print_steps "$TABLE" > "$T/printed"
has "print_steps says why a step was not run" "$T/printed" "(two did not pass)"

printf 'test a ... ok\nSKIPPED: no captures\ntest b_or_is_skipped ... ok\n' > "$T/skiplog"
same "skipped_lines finds the SKIPPED line and not a test's name in small letters" "$(skipped_lines "$T/skiplog")" "2:SKIPPED: no captures"
show_file "exit code 3" "$T/r6" > "$T/shown"
has "show_file says so when a step printed nothing" "$T/shown" "(it printed nothing)"
has "show_file says how the step ended" "$T/shown" "ended with: exit code 3"

for s in image start copy-in unpack $INSIDE_STEPS copy-out cleanup; do check "step_timeout has a limit for $s" step_timeout "$s"; done
refuse "step_timeout refuses a name that is not a step" step_timeout no-such-step
check "valid_timeout clippy=60" valid_timeout clippy=60
for v in clippy clippy= clippy=0 clippy=x =60 no-such-step=60; do refuse "valid_timeout refuses '$v'" valid_timeout "$v"; done
same "limit_of: the default" "$(TIMEOUTS='' limit_of reserve-engine)" 7200
same "limit_of: the last --timeout that names the step" "$(TIMEOUTS="clippy=5 fetch=9 clippy=7" limit_of clippy)" 7
same "part_of_run: a default run has clippy" "$(part_of_run clippy 0 0 && echo yes)" yes
same "part_of_run: a default run has no test-umask-002" "$(part_of_run test-umask-002 0 0 || echo no)" no
same "part_of_run: --package adds package" "$(part_of_run package 0 1 && echo yes)" yes
same "part_of_run: --package adds nothing else" "$(part_of_run reserve-engine 0 1 || echo no)" no
same "part_of_run: --full has reserve-engine" "$(part_of_run reserve-engine 1 0 && echo yes)" yes

# A case's own clock for a watchdog of lib.sh or step.sh, whose time passes in `sleep` and is read with `date +%s`: its
# first second passes only when the case says so, by a line into $CLOCK/tick; what a command writes to it is that line.
CLOCKED=$T/clocked
mkdir "$CLOCKED"
cat > "$CLOCKED/sleep" <<'FAKE'
#!/bin/sh
if mkdir "$CLOCK/first" 2>/dev/null; then read -r _ < "$CLOCK/tick"; else /bin/sleep "${1:?}"; fi
echo $(($(cat "$CLOCK/now") + $1)) > "$CLOCK/now"
FAKE
cat > "$CLOCKED/date" <<'FAKE'
#!/bin/sh
[ "$*" = +%s ] && exec cat "$CLOCK/now"
exec /bin/date "$@"
FAKE
chmod 755 "$CLOCKED/sleep" "$CLOCKED/date"
# new_clock NAME: sets CLOCK. $CLOCK/never is a pipe nobody writes to: a command that reads it does not end by itself.
new_clock() {
  CLOCK=$T/clock-$1
  mkdir "$CLOCK" && mkfifo "$CLOCK/tick" "$CLOCK/never" && echo 1000 > "$CLOCK/now" || { echo "STOP: no clock under $T"; exit 2; }
}
# let_pass: the second a watchdog still waits for passes, so that it ends.
let_pass() { time_limit "$HANG_GUARD" sh -c 'echo > "$1"' sh "$CLOCK/tick" || bad "a watchdog never came to its clock"; }
# clocked COMMAND...: the command with the case's clock, under the hang guard.
clocked() { time_limit "$HANG_GUARD" env CLOCK="$CLOCK" PATH="$CLOCKED:$PATH" "$@"; }

new_clock past
clocked sh -c '. "$1/lib.sh"; run_limited 1 sh -c "echo > \"\$CLOCK/tick\"; exec cat \"\$CLOCK/never\""' sh "$CI" 2>/dev/null
same "run_limited stops a command that does not end, past its limit, and says so with 124" "$?" 124
run_limited 30 sh -c 'exit 4'; same "run_limited returns the command's own exit code" "$?" 4
new_clock pipe
# The inner shell's output is read here inside the guard: the read ends only when nothing holds the pipe any more.
OUT=$(clocked sh -c 'out=$(sh -c ". \"\$1/lib.sh\"; run_limited 30 echo out" sh "$1") && printf %s "$out"' sh "$CI")
same "run_limited passes the command's output through, and its watchdog holds no pipe of the caller open: it returns although no second has passed" "$? $OUT" "0 out"
let_pass

# -- 3. inside/: step.sh, the checkout, the cache, the package step ---------------------------------------------------------
echo "== inside/step.sh"
STEPTMP=$T/steptmp; mkdir "$STEPTMP"
step_sh() { env TMPDIR="$STEPTMP" sh "$CI/inside/step.sh" "$@"; }
step_sh demo sh -c 'printf "to stdout, no newline"; echo "to stderr" >&2; exit 7' > "$T/step.log" 2>"$T/step.err"
same "step.sh exits with the command's exit code" "$?" 7
same "step.sh ends the output with the result line, although the command's last line had no newline" "$(result_rc "$T/step.log" demo)" 7
has "step.sh joins standard error to standard output" "$T/step.log" "to stderr"
same "step.sh writes nothing to standard error itself" "$(wc -c < "$T/step.err" | tr -d ' ')" 0
refuse "step.sh without a command is refused" step_sh demo
# with NAME=VALUE COMMAND...: the setting holds for that command only. A setting written before a function stays set after the
# call in the sh of a Mac (bash 3.2 as sh); in a subshell it ends with the command.
with() { ( export "$1"; shift; "$@" ); }
# step_clocked LOG COMMAND...: step.sh with the case's clock, its output through a pipe into LOG. It returns only once
# every process that holds that pipe has ended, the command and what the command started among them.
step_clocked() {
  log=$1; shift
  clocked env TMPDIR="$STEPTMP" sh -c 'log=$1; shift; sh "$@" 2>&1 | cat > "$log"' sh "$log" "$CI/inside/step.sh" "$@"
}
new_clock quick
step_clocked "$T/step-quick.log" --timeout 30 demo sh -c 'echo quick; exit 5'
same "step.sh within its limit returns although no second has passed, not at the limit" "$?" 0
same "step.sh within its limit: the command's exit code" "$(result_rc "$T/step-quick.log" demo)" 5
same "step.sh within its limit has no timeout line" "$(timeout_line "$T/step-quick.log")" ""
let_pass
# Where the processes cannot be listed, step.sh stops the command alone: then what it started does not hold the pipe.
BELOW='cat "$CLOCK/never" &'
if [ ! -r /proc/self/stat ] && ! ps -e -o pid= >/dev/null 2>&1; then
  BELOW='cat "$CLOCK/never" > /dev/null 2>&1 &'
  echo "NOTE: not checked here: that step.sh stops the processes below a command (ps is not permitted in this shell; inside the container it reads /proc)"
fi
new_clock late
step_clocked "$T/step-late.log" --timeout 1 demo sh -c "$BELOW"' echo $! > "$CLOCK/below"; echo > "$CLOCK/tick"; exec cat "$CLOCK/never"'
same "step.sh past its limit ends, and the process below the command with it" "$?" 0
same "step.sh past its limit: rc=124" "$(result_rc "$T/step-late.log" demo)" 124
same "step.sh past its limit: the log says timeout" "$(timeout_line "$T/step-late.log")" "CI-LINUX-TIMEOUT step=demo limit=1"
has "and why, in words" "$T/step-late.log" "timeout: the step ran past its limit of 1 s"
kill "$(cat "$CLOCK/below")" 2>/dev/null
new_clock deaf
with CI_STEP_GRACE=1 step_clocked "$T/step-deaf.log" --timeout 1 demo sh -c 'trap "" TERM; echo > "$CLOCK/tick"; exec cat "$CLOCK/never"'
same "step.sh: a command that ignores TERM ends after the grace" "$?" 0
same "step.sh: a command that ignores TERM gets KILL" "$(result_rc "$T/step-deaf.log" demo)" 124
check "step.sh --stop with no step running" step_sh --stop
same "step.sh leaves no state of its own behind" "$(ls -A "$STEPTMP")" ""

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

echo "== inside/move-checkout.sh: the kept checkout moved to the next commit by git"
# clone1 is at the first commit. Left in it as a run might: a changed tracked file, an untracked one, an ignored one.
# A time in the past, which writing the file again could not leave as it is.
touch -t 202001010000 "$T/clone1/Cargo.lock"
git -C "$T/clone1" update-index --refresh -q
UNCHANGED=$(mtime "$T/clone1/Cargo.lock")
echo "changed by a test" >> "$T/clone1/Cargo.toml"
echo stray > "$T/clone1/crates/left-by-a-test"
mkdir "$T/clone1/target"; echo built > "$T/clone1/target/product"
check "move-checkout.sh moves the kept checkout to the linked work tree's commit" sh "$CI/inside/move-checkout.sh" "$T/linked.bundle" "$T/clone1" "$LINKED_COMMIT"
same "the checkout is at that commit" "$(git -C "$T/clone1" rev-parse HEAD)" "$LINKED_COMMIT"
holds "the commit's new file is there" [ -f "$T/clone1/second.txt" ]
same "the changed tracked file is the commit's again" "$(cat "$T/clone1/Cargo.toml")" "stands for Cargo.toml"
gone "the untracked and the ignored file are gone" "$T/clone1/crates/left-by-a-test" "$T/clone1/target"
same "a file the commits share was not written again (so cargo does not rebuild for it)" "$(mtime "$T/clone1/Cargo.lock")" "$UNCHANGED"
refuse "move-checkout.sh stops if the bundle is not of the commit it was told" sh "$CI/inside/move-checkout.sh" "$T/repo.bundle" "$T/clone1" "$LINKED_COMMIT"
has "and says both commits" "$T/last.out" "STOP: the checkout is at $REPO_COMMIT"
mkdir "$T/not-a-checkout"
refuse "move-checkout.sh stops where there is no kept checkout" sh "$CI/inside/move-checkout.sh" "$T/repo.bundle" "$T/not-a-checkout" "$REPO_COMMIT"

echo "== cache_is_never_shared_between_keys"
D0=sha256:$(printf '%064d' 0)
k() { cache_key "$1" "$2" "$3" | cache_name; }
BASE=$(k img:a "$D0" "1 1")
case "$BASE" in procession-ci-cache-[0-9]*) ok "cache_is_never_shared_between_keys: the name is procession-ci-cache-<CRC>: $BASE" ;; *) bad "cache_is_never_shared_between_keys: the name: $BASE" ;; esac
same "cache_is_never_shared_between_keys: the same key, the same cache" "$(k img:a "$D0" "1 1")" "$BASE"
holds "cache_is_never_shared_between_keys: another image tag (toolchain, Containerfile), another cache" [ "$(k img:b "$D0" "1 1")" != "$BASE" ]
holds "cache_is_never_shared_between_keys: another image digest (the image built again), another cache" [ "$(k img:a sha256:"$(printf '%064d' 1)" "1 1")" != "$BASE" ]
holds "cache_is_never_shared_between_keys: another Cargo.lock, another cache" [ "$(k img:a "$D0" "2 1")" != "$BASE" ]
# shellcheck disable=SC2034
holds "cache_is_never_shared_between_keys: another layout, another cache" [ "$( CACHE_LAYOUT=2; k img:a "$D0" "1 1")" != "$BASE" ]
same "image_digest takes the digest from what image inspect printed" "$(printf '[{"id": "%s"}]\n' "$D0" > "$T/inspect"; image_digest "$T/inspect")" "$D0"
printf '[{"stand-in": true}]\n' > "$T/inspect-none"
refuse "image_digest: none there, none made up" image_digest "$T/inspect-none"
same "lock_sum is of the commit's Cargo.lock, not the work tree's" "$(echo changed >> "$REPO/Cargo.lock"; lock_sum "$REPO" "$REPO_COMMIT"; g -C "$REPO" checkout -q -- Cargo.lock)" "$(git -C "$REPO" show "$REPO_COMMIT:Cargo.lock" | cksum | awk '{print $1 " " $2}')"

# inside/cache.sh on a stand-in for /work.
cache_work() {
  rm -rf "$T/work"; mkdir -p "$T/work/cargo-home/registry" "$T/work/target/debug/deps" "$T/work/target/debug/.fingerprint" \
    "$T/work/target/tmp" "$T/work/target-root/debug" "$T/work/procession/.git" "$T/work/target-package/release" "$T/work/package" "$T/work/lost+found"
  echo crate > "$T/work/cargo-home/registry/crate"; echo lib > "$T/work/target/debug/deps/libx.rlib"
  echo fp > "$T/work/target/debug/.fingerprint/x"; echo old > "$T/work/target/debug/pledge"
  echo t > "$T/work/target/tmp/left"; echo old > "$T/work/target-root/debug/linux_rt"
  echo old > "$T/work/target-package/release/player"; echo old > "$T/work/package/old.tar.gz"
  echo stray > "$T/work/stray"; echo dot > "$T/work/.dotfile"
}
printf 'procession-linux-ci cache layout 1\nimage a\nimage-digest d\ncargo-lock 1 1\n' > "$T/key-a"
printf 'procession-linux-ci cache layout 1\nimage a\nimage-digest d\ncargo-lock 2 1\n' > "$T/key-b"
cache_work; cp "$T/key-b" "$T/work/KEY"
CI_CACHE_FULL=101 sh "$CI/inside/cache.sh" "$T/work" "$T/key-a" > "$T/cache.out" 2>&1
same "cache_is_never_shared_between_keys: a volume made for another key (a CRC that collides, too) is cold" "$(sed -n 's/^FACT cache=\([a-z-]*\).*/\1/p' "$T/cache.out")" cold
gone "cache_is_never_shared_between_keys: nothing of the other key is left: no crate, no build output, no checkout" \
  "$T/work/cargo-home" "$T/work/target" "$T/work/target-root" "$T/work/procession"
holds "cache_is_never_shared_between_keys: the volume now holds this run's key" cmp -s "$T/work/KEY" "$T/key-a"
holds "lost+found stays" [ -d "$T/work/lost+found" ]
cache_work
CI_CACHE_FULL=101 sh "$CI/inside/cache.sh" "$T/work" "$T/key-a" > "$T/cache.out" 2>&1
same "cache_is_never_shared_between_keys: a volume with no key is cold too" "$(sed -n 's/^FACT cache=\([a-z-]*\).*/\1/p' "$T/cache.out")" cold
gone "and is emptied" "$T/work/target" "$T/work/cargo-home"
cache_work; cp "$T/key-a" "$T/work/KEY"
CI_CACHE_FULL=101 sh "$CI/inside/cache.sh" "$T/work" "$T/key-a" > "$T/cache.out" 2>&1
same "the same key is warm" "$(sed -n 's/^FACT cache=\([a-z-]*\).*/\1/p' "$T/cache.out")" warm
present "warm: the crates, the build output and the checkout are kept" "$T/work/cargo-home/registry/crate" "$T/work/target/debug/deps/libx.rlib" \
  "$T/work/target/debug/.fingerprint/x" "$T/work/procession/.git"
gone "warm: the binaries cargo copied into debug/ (last build wins) and target/tmp are removed" \
  "$T/work/target/debug/pledge" "$T/work/target-root/debug/linux_rt" "$T/work/target/tmp"
gone "warm: everything else on /work is removed, dot files too" "$T/work/stray" "$T/work/.dotfile"
cache_work; cp "$T/key-a" "$T/work/KEY"
CI_CACHE_FULL=0 sh "$CI/inside/cache.sh" "$T/work" "$T/key-a" > "$T/cache.out" 2>&1
same "a warm cache over its fill limit is reset" "$(sed -n 's/^FACT cache=\([a-z-]*\).*/\1/p' "$T/cache.out")" reset-full
gone "reset: the build output goes" "$T/work/target" "$T/work/target-root"
present "reset: the crates stay" "$T/work/cargo-home/registry/crate"

echo "== release_binaries_never_come_from_the_cache"
cache_work; cp "$T/key-a" "$T/work/KEY"
CI_CACHE_FULL=101 sh "$CI/inside/cache.sh" "$T/work" "$T/key-a" > /dev/null 2>&1
gone "release_binaries_never_come_from_the_cache: a run with the cache starts without the release target and archive of the last" \
  "$T/work/target-package" "$T/work/package"
# The package step's own functions (inside/common.sh), on a stand-in for /work with a stale release build and the cache's.
cache_work
mkdir -p "$T/work/procession/ci/package"
cat > "$T/work/procession/ci/package/package.sh" <<'STUB'
#!/bin/sh
# Stand-in for package.sh: what the build would see.
{ echo "target=$CARGO_TARGET_DIR"; echo "args=$*"; echo "in-target=$(ls -A "$CARGO_TARGET_DIR" | tr '\n' ' ')"; } > "$PACKAGE_SEEN"
STUB
(
  . "$CI/inside/common.sh"
  # shellcheck disable=SC2034
  WORK=$T/work CHECKOUT=$T/work/procession
  # shellcheck disable=SC2034
  TARGET_DIR=$WORK/target PACKAGE_TARGET=$WORK/target-package PACKAGE_DIR=$WORK/package
  fresh_package_dirs "$(id -un)" || exit 1
  # CARGO_TARGET_DIR is the cache's, as /etc/profile.d/ci-target.sh sets it for the builder's login shells.
  env CARGO_TARGET_DIR="$TARGET_DIR" PACKAGE_SEEN="$T/package.seen" sh -c "$(package_command)"
) > "$T/package.out" 2>&1
has "release_binaries_never_come_from_the_cache: package.sh builds in its own target, not the cache's" "$T/package.seen" "target=$T/work/target-package"
has "release_binaries_never_come_from_the_cache: that target is empty when the build starts" "$T/package.seen" "in-target="
same "release_binaries_never_come_from_the_cache: nothing of an older release build is in it" "$(sed -n 's/^in-target=//p' "$T/package.seen" | tr -d ' ')" ""
holds "release_binaries_never_come_from_the_cache: no older archive is left where the new one goes" [ ! -e "$T/work/package/old.tar.gz" ]
has "release_binaries_never_come_from_the_cache: the step package uses those functions" "$CI/inside/root-step.sh" 'fresh_package_dirs "$BUILDER"'
has "and builds with their command" "$CI/inside/root-step.sh" 'COMMAND=$(package_command)'

# -- 4. run.sh against the stand-in --------------------------------------------------------------------------------------
echo "== run.sh against the stand-in (no container runs)"
BIN=$T/bin; mkdir "$BIN"
printf '#!/bin/sh\nexec sh "%s/tests/fake-container.sh" "$@"\n' "$CI" > "$BIN/container-stand-in"
# The df stand-in: the free space the stand-in's state says (default 200 GiB).
cat > "$BIN/df-stand-in" <<'DF'
#!/bin/sh
kib=$(cat "$FAKE_STATE/free-kib" 2>/dev/null) || kib=209715200
echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
echo "stand-in 999999999 1 $kib 1% /"
DF
chmod 0755 "$BIN/container-stand-in" "$BIN/df-stand-in"
# run.sh runs on a Mac only: it stops unless `uname -s` says Darwin, and it wants sysctl. Elsewhere two more stand-ins say
# so, from here to the end of this script; every other question to uname gets the real answer. On a Mac neither is made.
if [ "$(uname -s)" != Darwin ]; then
  REAL_UNAME=$(command -v uname) || { echo "STOP: uname is not installed"; exit 2; }
  cat > "$BIN/uname" <<UNAME
#!/bin/sh
[ "\$*" = -s ] && { echo Darwin; exit 0; }
exec "$REAL_UNAME" "\$@"
UNAME
  printf '#!/bin/sh\nexit 1\n' > "$BIN/sysctl"
  chmod 0755 "$BIN/uname" "$BIN/sysctl"
  PATH=$BIN:$PATH
  export PATH
fi
N=0
SHARED=
# (--cpus is always given here: the default reads `sysctl -n hw.ncpu`, which a sandboxed shell may be denied. The default itself
# is therefore not exercised by these tests.)
# drive NAME [VAR=VALUE...] -- [RUN.SH ARGUMENTS...]: one run of run.sh against the stand-in, a fresh one unless SHARED names
# the state of an earlier one (the tool's volumes and containers, the lock). Sets RC, OUTDIR, STATE, SCREEN.
drive() {
  N=$((N + 1)); label=$1; shift
  if [ -n "$SHARED" ]; then STATE=$SHARED; else STATE=$T/state$N; mkdir "$STATE"; fi
  OUTDIR=$T/out$N; SCREEN=$T/screen$N
  vars=
  while [ "$1" != -- ]; do vars="$vars $1"; shift; done
  shift
  # shellcheck disable=SC2086
  env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_DF="$BIN/df-stand-in" CI_LINUX_STATE="$STATE/home" \
    $vars sh "$CI/run.sh" --cpus 4 --out "$OUTDIR" "$@" > "$SCREEN" 2>&1
  RC=$?
  echo "-- $label: exit code $RC"
}
# tool_in STATE ARGUMENT...: the stand-in, as the operator would call the tool by hand.
tool_in() { s=$1; shift; env FAKE_STATE="$s" sh "$CI/tests/fake-container.sh" "$@"; }
state_of() { status_of "$OUTDIR/steps.tsv" "$1"; }
steps_run() { awk -F '\t' '{ printf "%s ", $1 }' "$OUTDIR/steps.tsv"; }
volumes() { ls "$STATE/volumes" 2>/dev/null | tr '\n' ' '; }
containers() { ls "$STATE/containers" 2>/dev/null | tr '\n' ' '; }
before() { g -C "$REPO" status --porcelain --ignored; find "$REPO" -type f ! -path '*/.git/*' | sort; }
IMAGE_TAG=$(image_tag 1.97.0 "$CI/Containerfile")
# key_name CHECKOUT [DIGEST]: the cache's name a run of that checkout's commit must use.
key_name() { cache_key "$IMAGE_TAG" "${2:-$D0}" "$(lock_sum "$1" "$(git -C "$1" rev-parse HEAD)")" | cache_name; }
CACHE1=$(key_name "$REPO")

DEFAULT_STEPS="image start copy-in unpack prepare fetch test-umask-022 clippy pact-guard player-service admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt admin-root collect copy-out cleanup"
FULL_STEPS="image start copy-in unpack prepare fetch test-umask-022 test-umask-002 test-umask-077 clippy clippy-sets pact-guard probe-test-verbs player-service reserve-engine admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt admin-root package collect copy-out cleanup"

before > "$T/before"
drive "a default run, every step passes" -- "$REPO"
same "exit code 0 when every step passed" "$RC" 0
has "RESULT.txt says PASSED" "$OUTDIR/RESULT.txt" "RESULT: PASSED"
same "the steps of a default run, in order" "$(steps_run)" "$DEFAULT_STEPS "
has "RESULT.txt names the steps that are not part of a default run, as such" "$OUTDIR/RESULT.txt" "not part of this run (--full adds them): test-umask-002 test-umask-077 clippy-sets probe-test-verbs reserve-engine package"
hasnot "and they are not in the table of steps" "$OUTDIR/steps.tsv" "reserve-engine"
has "the screen names them too" "$SCREEN" "not part of this run (--full adds them):"
has "RESULT.txt has the commit" "$OUTDIR/RESULT.txt" "commit:        $REPO_COMMIT"
has "RESULT.txt has the architecture the prepare step wrote" "$OUTDIR/RESULT.txt" "architecture=aarch64"
has "RESULT.txt says that the earlier runs were on x86-64" "$OUTDIR/RESULT.txt" "x86-64"
has "RESULT.txt names the image" "$OUTDIR/RESULT.txt" "image:         procession-linux-ci:rust-1.97.0-c"
has "RESULT.txt counts the untracked file that was not tested" "$OUTDIR/RESULT.txt" "untracked:     1 file(s)"
has "RESULT.txt holds the logs whole" "$OUTDIR/RESULT.txt" "==================== test-umask-022: PASS"
has "RESULT.txt names the build cache and that it was cold" "$OUTDIR/RESULT.txt" "build cache:   $CACHE1, cold"
has "RESULT.txt has the free space" "$OUTDIR/RESULT.txt" "free space:    200 GiB at the start, 200 GiB at the end"
has "RESULT.txt has the step limits" "$OUTDIR/RESULT.txt" "test-umask-022=3600"
has "the cache volume was made with its cap" "$STATE/calls" "volume create -s 40g --label procession-ci-key=${CACHE1#procession-ci-cache-} $CACHE1"
has "the container has the cache as /work" "$STATE/calls" "--volume $CACHE1:/work"
has "the prepare step was told the cache is used" "$STATE/calls" "prepare.sh $REPO_COMMIT 1.97.0 cached"
has "each step inside runs with its limit" "$STATE/calls" "step.sh --timeout 3600 test-umask-022 sh /ci/inside/user-step.sh test 022"
same "the container was deleted, and the build cache stays" "$(containers)|$(volumes)" "|$CACHE1 "
holds "the lock was released" [ ! -e "$STATE/home/cache.lock" ]
[ ! -e "$OUTDIR/stage" ] && ok "the staging directory was removed" || bad "the staging directory is still there"
[ -s "$OUTDIR/results.tar" ] && ok "the packed file from the container is in the result directory" || bad "no results.tar"
tar -tf "$STATE/in.tar" > "$T/in.list" 2>&1
has "what was copied in holds the bundle" "$T/in.list" "head.bundle"
has "what was copied in holds the steps' scripts" "$T/in.list" "inside/step.sh"
has "what was copied in holds the cache's key" "$T/in.list" "cache-key"
hasnot "what was copied in holds no Apple metadata file" "$T/in.list" "._"
has "player service is its own step, after pact-guard" "$STATE/calls" "step.sh --timeout 1800 player-service sh /ci/inside/user-step.sh player-service"
has "and it builds p-layer with the feature service-tests" "$CI/inside/user-step.sh" "cargo test -p p-layer --offline --features service-tests"
has "the repository engine builds p-reserve-core and p-reserve with the engine" "$CI/inside/user-step.sh" "cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests"
same "step_script: clippy-sets" "$(step_script clippy-sets)" "user-step.sh clippy-sets"
has "the image is asked to have node: the Containerfile installs nodejs" "$CI/Containerfile" " nodejs "
has "prepare refuses an image without node" "$CI/inside/prepare.sh" "restic cc node; do"
has "the facts say node's version" "$CI/inside/facts.sh" "fact node node --version"
has "the clippy sets are the workspace's own script, not a list kept here" "$CI/inside/user-step.sh" "SETS=crates/p-act/proposals/clippy-sets.sh"
hasnot "no feature set is named in ci/linux's step" "$CI/inside/user-step.sh" "https-client"
has "the container's clippy sets are ci/clippy-sets.txt" "$CI/../../crates/p-act/proposals/clippy-sets.sh" "SETS=ci/clippy-sets.txt"
has "the sweep's clippy sets are the same list" "$CI/../sweep/sweep.sh" "done < ci/clippy-sets.txt"
has "the container was started with --init and the work volume" "$STATE/calls" "--init"
has "the release workflow can read the Rust version (RUST= at the start of a line)" "$CI/run.sh" "RUST=1.97.0"
before > "$T/after"
if cmp -s "$T/before" "$T/after"; then ok "the checkout is as it was: no file added, removed or reported changed by git"; else bad "the run changed the checkout"; diff "$T/before" "$T/after" | sed 's/^/    | /'; fi

drive "--full" -- --full "$REPO"
same "exit code 0" "$RC" 0
same "the steps of --full, in order" "$(steps_run)" "$FULL_STEPS "
has "RESULT.txt says it was the full run" "$OUTDIR/RESULT.txt" "run:           full (--full)"
has "the test run was asked for with umask 077" "$STATE/calls" "user-step.sh test 077"
has "clippy per feature set is its own step, after the workspace's clippy" "$STATE/calls" "step.sh --timeout 3600 clippy-sets sh /ci/inside/user-step.sh clippy-sets"
has "the repository engine is its own step, with its own limit" "$STATE/calls" "step.sh --timeout 7200 reserve-engine sh /ci/inside/user-step.sh reserve-engine"
has "package runs through root-step.sh" "$STATE/calls" "step.sh --timeout 3600 package sh /ci/inside/root-step.sh package"

drive "one test run fails" FAKE_FAIL_STEP=test-umask-022 -- "$REPO"
same "exit code 1 when a step failed" "$RC" 1
has "RESULT.txt says FAILED" "$OUTDIR/RESULT.txt" "RESULT: FAILED"
same "the failed step is FAIL" "$(state_of test-umask-022)" FAIL
same "clippy after it still ran" "$(state_of clippy)" PASS
same "Stage A still ran" "$(state_of stage-a3)" PASS
has "the screen shows the failed step's whole output" "$SCREEN" "| CI-LINUX-RESULT step=test-umask-022 rc=3"
has "and that the cache can be ruled out" "$SCREEN" "to rule the cache out:  sh $CI/run.sh --fresh"
same "the container was deleted after a failure" "$(containers)" ""
drive "--full: a test run of --full fails" FAKE_FAIL_STEP=test-umask-002 -- --full "$REPO"
same "the failed step is FAIL" "$(state_of test-umask-002)" FAIL
same "the test run after it still ran" "$(state_of test-umask-077)" PASS

drive "prepare fails" FAKE_FAIL_STEP=prepare -- "$REPO"
same "exit code 1" "$RC" 1
for s in fetch test-umask-022 clippy admin-check admin-undo syslog stage-a1 stage-a-undo collect copy-out; do same "$s is NOT-RUN after prepare failed" "$(state_of "$s")" NOT-RUN; done
same "cleanup still ran" "$(state_of cleanup)" PASS
has "RESULT.txt has what prepare printed before it failed" "$OUTDIR/RESULT.txt" "architecture=aarch64"

drive "the image does not build" FAKE_FAIL_STEP=image -- "$REPO"
same "exit code 1" "$RC" 1
same "start is NOT-RUN" "$(state_of start)" NOT-RUN
has "RESULT.txt says kernel and architecture are unknown" "$OUTDIR/RESULT.txt" "UNKNOWN: the prepare step did not get as far"
hasnot "no container was started" "$STATE/calls" "run --detach"
holds "the lock was released" [ ! -e "$STATE/home/cache.lock" ]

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
has "the step ran as root, through root-step.sh" "$STATE/calls" "usher-linux-rt sh /ci/inside/root-step.sh usher-linux-rt"
same "collect still ran" "$(state_of collect)" PASS
drive "linux_rt skips and fails" FAKE_SKIP_STEP=usher-linux-rt FAKE_FAIL_STEP=usher-linux-rt -- "$REPO"
same "a skip line with a failed command is FAIL" "$(state_of usher-linux-rt)" FAIL
has "RESULT.txt says FAILED" "$OUTDIR/RESULT.txt" "RESULT: FAILED"

drive "the administrators' tests as root fail" FAKE_FAIL_STEP=admin-root -- "$REPO"
same "the step is FAIL" "$(state_of admin-root)" FAIL
same "exit code 1" "$RC" 1
same "collect still ran" "$(state_of collect)" PASS
has "the step ran as root, through root-step.sh" "$STATE/calls" "admin-root sh /ci/inside/root-step.sh admin-root"

drive "--package: the archive step is asked for" -- --package "$REPO"
same "exit code 0" "$RC" 0
same "package runs after the tests and before collect, and nothing else of --full" "$(steps_run)" "${DEFAULT_STEPS%collect copy-out cleanup}package collect copy-out cleanup "
drive "--package: the archive step fails" FAKE_FAIL_STEP=package -- --package "$REPO"
same "exit code 1" "$RC" 1
same "collect still ran" "$(state_of collect)" PASS

drive "the copy out fails" FAKE_FAIL_STEP=copy-out -- "$REPO"
same "exit code 1" "$RC" 1
same "copy-out is FAIL" "$(state_of copy-out)" FAIL

echo "== --fresh"
drive "--fresh" -- --fresh "$REPO"
same "exit code 0" "$RC" 0
has "RESULT.txt says no build cache was used" "$OUTDIR/RESULT.txt" "build cache:   none (--fresh)"
has "a volume of its own was made, with --work-size's default" "$STATE/calls" "volume create -s 60g procession-ci-"
same "and deleted with the container: nothing is left" "$(containers)|$(volumes)" "|"
has "the prepare step was told fresh" "$STATE/calls" "1.97.0 fresh"
tar -tf "$STATE/in.tar" | grep -q cache-key && bad "--fresh copied a cache's key in" || ok "--fresh copies no cache's key in"
holds "--fresh takes no lock" [ ! -e "$STATE/home" ]
drive "--work-size without --fresh" -- --work-size 80g "$REPO"
same "exit code 2: the cache's size is fixed" "$RC" 2
drive "no image digest can be read" FAKE_NO_DIGEST=1 -- "$REPO"
same "exit code 0: the run goes as --fresh" "$RC" 0
has "and RESULT.txt says why" "$OUTDIR/RESULT.txt" "build cache:   none (no image digest in what container image inspect printed"
same "nothing is left of it" "$(containers)|$(volumes)" "|"

echo "== cache_is_never_shared_between_keys: the runs"
mkdir "$T/keys"; SHARED=$T/keys
drive "first run with the cache" -- "$REPO"
same "cache_is_never_shared_between_keys: the first run builds in the volume of its key" "$(volumes)" "$CACHE1 "
drive "the same commit again" -- "$REPO"
has "cache_is_never_shared_between_keys: the same key reuses its cache, warm" "$OUTDIR/RESULT.txt" "build cache:   $CACHE1, warm"
has "a warm run needs no new volume" "$SCREEN" "build cache: $CACHE1 (there: it is reused)"
echo "changed" >> "$REPO/Cargo.lock"; g -C "$REPO" commit -q -a -m "another Cargo.lock"
CACHE2=$(key_name "$REPO")
holds "another Cargo.lock in the commit gives another name" [ "$CACHE2" != "$CACHE1" ]
drive "a commit with another Cargo.lock" -- "$REPO"
same "exit code 0" "$RC" 0
has "cache_is_never_shared_between_keys: another Cargo.lock mounts another cache" "$STATE/calls" "--volume $CACHE2:/work"
has "cache_is_never_shared_between_keys: and that one is cold" "$OUTDIR/RESULT.txt" "build cache:   $CACHE2, cold"
same "cache_is_never_shared_between_keys: the old cache is deleted, one is kept" "$(volumes)" "$CACHE2 "
has "RESULT.txt says which cache was deleted" "$OUTDIR/RESULT.txt" "deleted, made for another key: $CACHE1"
CACHE3=$(key_name "$REPO" "sha256:$(printf '%064d' 3)")
drive "the image built again (another digest)" FAKE_DIGEST="sha256:$(printf '%064d' 3)" -- "$REPO"
has "cache_is_never_shared_between_keys: another image digest mounts another cache" "$STATE/calls" "--volume $CACHE3:/work"
same "and only that one is left" "$(volumes)" "$CACHE3 "
tool_in "$T/keys" volume create procession-ci-20261120-100446-67848
drive "a volume of an older single run is there" FAKE_DIGEST="sha256:$(printf '%064d' 3)" -- "$REPO"
has "it is named, with how to delete it" "$SCREEN" "container volume delete procession-ci-20261120-100446-67848"
same "and not deleted by the run" "$(volumes)" "procession-ci-20261120-100446-67848 $CACHE3 "
SHARED=

echo "== free space on the Mac"
mkdir "$T/space"; SHARED=$T/space
echo $((40 * 1048576)) > "$T/space/free-kib"
drive "a cold run with 40 GiB free" -- "$REPO"
same "exit code 2: refused" "$RC" 2
has "the STOP line says how much is free and needed" "$SCREEN" "STOP: the Mac has 40 GiB free"
hasnot "no container was started" "$STATE/calls" "run --detach"
holds "the lock was released" [ ! -e "$STATE/home/cache.lock" ]
echo $((200 * 1048576)) > "$T/space/free-kib"
drive "a cold run with 200 GiB free" -- "$REPO"
same "exit code 0" "$RC" 0
echo $((40 * 1048576)) > "$T/space/free-kib"
drive "a warm run with 40 GiB free" -- "$REPO"
same "exit code 0: a warm run needs less" "$RC" 0
has "but it warns" "$SCREEN" "WARN: the Mac has 40 GiB free"
has "and names the cache, with how to drop it" "$SCREEN" "--drop-cache"
drive "--fresh with 40 GiB free" -- --fresh "$REPO"
same "exit code 2: --fresh builds everything" "$RC" 2
echo $((200 * 1048576)) > "$T/space/free-kib"
drive "the disk fills during the run" FAKE_LOW_AFTER=test-umask-022 -- "$REPO"
same "exit code 1" "$RC" 1
same "the step during which it filled is as it ended" "$(state_of test-umask-022)" PASS
same "the next step is NOT-RUN" "$(state_of clippy)" NOT-RUN
has "with the reason" "$OUTDIR/steps.tsv" "the Mac has 5 GiB free: a step now could fail from EIO, not from the commit"
same "Stage A is NOT-RUN" "$(state_of stage-a1)" NOT-RUN
same "collect still runs" "$(state_of collect)" PASS
same "copy-out still runs" "$(state_of copy-out)" PASS
same "cleanup still runs" "$(state_of cleanup)" PASS
SHARED=

echo "== step limits"
drive "a step past its limit" FAKE_TIMEOUT=clippy -- --timeout clippy=7 "$REPO"
same "exit code 1" "$RC" 1
same "the step is FAIL" "$(state_of clippy)" FAIL
has "with the cause timeout" "$OUTDIR/steps.tsv" "timeout: past its limit of 7 s, stopped inside the container"
has "it was given the limit of --timeout" "$STATE/calls" "step.sh --timeout 7 clippy"
same "the run goes on with the next step" "$(state_of pact-guard)" PASS
same "and to its end" "$(state_of cleanup)" PASS
# The clock of the driver's watchdogs here: no second passes before the step the stand-in holds has said that it hangs.
mkdir "$T/hang-clock"
cat > "$T/hang-clock/sleep" <<'FAKE'
#!/bin/sh
until [ -s "$FAKE_STATE/hang.pid" ]; do [ -d "$FAKE_STATE" ] || exit 0; /bin/sleep 0.05; done
exec /bin/sleep "$@"
FAKE
chmod 755 "$T/hang-clock/sleep"
PLAIN_PATH=$PATH
PATH=$T/hang-clock:$PATH
drive "container exec does not return" FAKE_HANG=clippy CI_LINUX_BACKSTOP=1 -- --timeout clippy=1 "$REPO"
PATH=$PLAIN_PATH
same "exit code 1" "$RC" 1
has "the step is FAIL with the cause timeout" "$OUTDIR/steps.tsv" "timeout: past its limit of 1 s, and container exec did not return"
has "run.sh stopped the step inside" "$STATE/calls" "sh /ci/inside/step.sh --stop"
same "the container answered, so the run goes on" "$(state_of pact-guard)" PASS
if kill -0 "$(cat "$STATE/hang.pid")" 2>/dev/null; then bad "the container exec that did not return is still running"; kill "$(cat "$STATE/hang.pid")"; else ok "the container exec that did not return was stopped"; fi
drive "--timeout with a step that does not exist" -- --timeout no-such-step=5 "$REPO"
same "exit code 2" "$RC" 2

echo "== cache_is_mounted_by_one_container_at_a_time"
mkdir "$T/lockrun"
# Everything the first run starts holds descriptor 9, a pipe: its reader comes to its end only once all of that has ended.
mkfifo "$T/lockrun/held"
( cat "$T/lockrun/held" > /dev/null; : > "$T/lockrun/all-gone" ) &
env FAKE_STATE="$T/lockrun" FAKE_HANG=clippy CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_DF="$BIN/df-stand-in" \
  CI_LINUX_STATE="$T/lockrun/home" sh "$CI/run.sh" --cpus 4 --out "$T/out-first" "$REPO" > "$T/screen-first" 2>&1 9> "$T/lockrun/held" &
FIRST=$!
in_its_step() { [ -s "$T/lockrun/hang.pid" ] || ! kill -0 "$FIRST" 2>/dev/null; }
await "the first run to reach the step the stand-in holds" in_its_step
holds "the first run is in a step" [ -s "$T/lockrun/hang.pid" ]
SHARED=$T/lockrun
drive "a second run while the first uses the cache" -- "$REPO"
same "cache_is_mounted_by_one_container_at_a_time: the second run stops (exit code 2)" "$RC" 2
has "cache_is_mounted_by_one_container_at_a_time: and says which run has the cache" "$SCREEN" "the run with pid $FIRST uses it"
same "cache_is_mounted_by_one_container_at_a_time: only the first run started a container" "$(grep -c 'run --detach' "$T/lockrun/calls")" 1
holds "the second run made no result directory" [ ! -e "$OUTDIR" ]
kill -TERM "$FIRST"; wait "$FIRST"; FIRST_RC=$?
same "the interrupted run ends with 143" "$FIRST_RC" 143
same "the interrupted run deleted its container, and the cache stays" "$(containers)|$(volumes)" "|$CACHE2 "
holds "cache_is_mounted_by_one_container_at_a_time: the interrupted run released the lock" [ ! -e "$T/lockrun/home/cache.lock" ]
if await "what the interrupted run started to end" test -e "$T/lockrun/all-gone"; then ok "the interrupted run stopped its container exec"; else bad "the interrupted run left its container exec running"; kill "$(cat "$T/lockrun/hang.pid")"; fi
has "and said what it did" "$T/screen-first" "deleted the container"
drive "a run after the interrupted one" -- "$REPO"
same "exit code 0" "$RC" 0
has "warm: the interrupted run left the cache usable" "$OUTDIR/RESULT.txt" "build cache:   $CACHE2, warm"
SHARED=

echo "== a TERM between the start of a child and its record"
# The moment is set up with bash, which run.sh runs under here: its DEBUG trap sends run.sh the TERM before the command that
# records the child of the step clippy.
W=$T/moment; mkdir -p "$W/state" && mkfifo "$W/held" || exit 2
cat > "$W/bash-env" <<'HOOK'
unset BASH_ENV
set -T
trap 'if [ "$BASH_COMMAND" = "CHILD=\$!" ]; then case " $* " in *" clippy "*) trap - DEBUG; echo "$!" > "$FAKE_STATE/child.pid"; kill -TERM $$ ;; esac; fi' DEBUG
HOOK
# Everything the run starts holds descriptor 9, a pipe: its reader comes to its end only once all of that has ended.
( time_limit "$HANG_GUARD" cat "$W/held" > /dev/null && : > "$W/all-gone" ) &
READER=$!
time_limit "$HANG_GUARD" env BASH_ENV="$W/bash-env" FAKE_STATE="$W/state" FAKE_HANG=clippy CONTAINER_BIN="$BIN/container-stand-in" \
  CI_LINUX_DF="$BIN/df-stand-in" CI_LINUX_STATE="$W/home" bash "$CI/run.sh" --cpus 4 --out "$W/out" "$REPO" > "$W/screen" 2>&1 9> "$W/held"
MOMENT_RC=$?
wait "$READER"
holds "the TERM came between the start of the child and its record" [ -s "$W/state/child.pid" ]
same "the run ends with 143" "$MOMENT_RC" 143
if [ -e "$W/all-gone" ]; then ok "a TERM between the start of a child and its record leaves no child"
else bad "a TERM between the start of a child and its record left the child running"; kill "$(cat "$W/state/child.pid")"; fi

mkdir "$T/kept"; SHARED=$T/kept
drive "--keep" -- --keep "$REPO"
same "exit code 0" "$RC" 0
KEPT_NAME=$(containers | tr -d ' ')
case "$KEPT_NAME" in procession-ci-2*) ok "--keep leaves the container" ;; *) bad "--keep left: '$KEPT_NAME'" ;; esac
hasnot "--keep calls no delete" "$STATE/calls" "delete"
has "--keep prints how to delete" "$SCREEN" "container delete --force $KEPT_NAME"
has "--keep says the kept container holds the cache" "$SCREEN" "it has the build cache $CACHE2 mounted"
has "--keep prints how to run one step again, with the container's name" "$SCREEN" "--only STEP --container procession-ci-"
has "RESULT.txt has, per step, how the driver started it" "$OUTDIR/RESULT.txt" "sh /ci/inside/step.sh --timeout 1800 clippy sh /ci/inside/user-step.sh clippy"
has "RESULT.txt has, per step, the command the step says it ran inside" "$OUTDIR/RESULT.txt" "inside, as root:  the stand-in's command of stage-a2"
has "cache_is_mounted_by_one_container_at_a_time: the lock stays with the kept container" "$STATE/home/cache.lock/owner" "container=$KEPT_NAME keep=1"
drive "a run while a kept container has the cache" -- "$REPO"
same "cache_is_mounted_by_one_container_at_a_time: it stops (exit code 2)" "$RC" 2
has "cache_is_mounted_by_one_container_at_a_time: and says how to free the cache" "$SCREEN" "container delete --force $KEPT_NAME"
same "cache_is_mounted_by_one_container_at_a_time: no second container was started" "$(grep -c 'run --detach' "$STATE/calls")" 1
env FAKE_STATE="$T/kept" CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_STATE="$T/kept/home" sh "$CI/run.sh" --drop-cache > "$T/screen-drop" 2>&1
same "cache_is_mounted_by_one_container_at_a_time: --drop-cache is refused while the kept container has the cache" "$?" 2
same "and the cache is still there" "$(volumes)" "$CACHE2 "
tool_in "$T/kept" delete --force "$KEPT_NAME"
drive "a run after the kept container was deleted" -- "$REPO"
same "exit code 0: the lock of the kept container is taken over" "$RC" 0
has "and the screen says so" "$SCREEN" "note: taking over the lock"
env FAKE_STATE="$T/kept" CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_STATE="$T/kept/home" sh "$CI/run.sh" --drop-cache > "$T/screen-drop" 2>&1
same "--drop-cache: exit code 0" "$?" 0
has "--drop-cache says what it deleted" "$T/screen-drop" "deleted the build cache $CACHE2"
same "no cache is left" "$(volumes)" ""
env FAKE_STATE="$T/kept" CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_STATE="$T/kept/home" sh "$CI/run.sh" --drop-cache --fresh > "$T/screen-drop" 2>&1
same "--drop-cache with anything else: exit code 2" "$?" 2
SHARED=

echo "== --only"
drive "--only: one step in a kept container" -- --only clippy --container kept-one "$REPO"
same "exit code 0" "$RC" 0
same "the steps: the scripts copied in and unpacked, then the one step" "$(steps_run)" "copy-in unpack clippy "
has "the step ran in the container that was named" "$STATE/calls" "exec kept-one sh /ci/inside/step.sh --timeout 1800 clippy sh /ci/inside/user-step.sh clippy"
for word in build "run --detach" "volume create" delete; do hasnot "--only calls no '$word'" "$STATE/calls" "$word"; done
tar -tf "$STATE/in.tar" > "$T/only.list" 2>&1
has "--only copies the scripts in afresh" "$T/only.list" "inside/root-step.sh"
hasnot "--only does not copy a bundle in" "$T/only.list" "head.bundle"
has "RESULT.txt says that this was one step, not a run" "$OUTDIR/RESULT.txt" "THIS IS ONE STEP, clippy"
[ ! -e "$OUTDIR/stage" ] && ok "the staging directory was removed" || bad "the staging directory is still there"
holds "--only takes no lock: the kept container holds it" [ ! -e "$STATE/home" ]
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
drive "--only with --full" -- --only clippy --container kept-one --full "$REPO"
same "exit code 2" "$RC" 2
for s in $INSIDE_STEPS; do check "step_script knows $s" step_script "$s"; done
refuse "step_script refuses a name that is not a step" step_script cleanup
# shellcheck disable=SC2034
COMMIT=abc RUST=1.2.3 CACHE_MODE=cached
same "step_script: prepare gets the commit, the Rust version and the cache mode" "$(step_script prepare)" "prepare.sh abc 1.2.3 cached"
same "step_script: a test run gets its umask" "$(step_script test-umask-002)" "user-step.sh test 002"

echo "== refusals"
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
env FAKE_STATE="$STATE" CONTAINER_BIN="$BIN/container-stand-in" CI_LINUX_DF="$BIN/df-stand-in" CI_LINUX_STATE="$STATE/home" sh "$CI/run.sh" --cpus 4 --out "$T/full" "$REPO" > "$T/screen-full" 2>&1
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
has "--help says --fresh --full before a release" "$T/last.out" "sh ci/linux/run.sh --fresh --full"
has "--help lists the default limits" "$T/last.out" "reserve-engine=7200"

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

# -- the package script's release tag, its own function on a repository with tags ---------------------------------------
echo "== package.sh: the release a binary says it is"
R=$T/tagged
mkdir "$R"
tagged() { git -C "$R" -c user.name=t -c user.email=t@example.org -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
tagged -c init.defaultBranch=agent/test init -q .
tagged commit -q --allow-empty -m one
ONE=$(git -C "$R" rev-parse HEAD)
release_of() (
  cd "$R" || exit 9
  eval "$(sed -n '/^stop() {/p' "$PKG_SCRIPT")"
  eval "$(sed -n '/^release_of() {/,/^}/p' "$PKG_SCRIPT")"
  release_of "$@" 2>"$T/release.err"
)
same "a commit without a tag is no release" "$(release_of "$ONE" ""; echo $?)" "0"
refuse "a tag that does not exist is refused" release_of "$ONE" release-9
check "tags in the test's own repository" tagged tag v1
check "and one release-*" tagged tag release-1
same "the commit's one tag release-* is the release" "$(release_of "$ONE" "")" "release-1"
same "a tag named with --release is the release, whatever its form" "$(release_of "$ONE" v1)" "v1"
tagged tag release-2
refuse "several tags release-* are refused without --release" release_of "$ONE" ""
same "and --release says which" "$(release_of "$ONE" release-2)" "release-2"
tagged tag release+3
refuse "a tag a site bundle could not name is refused" release_of "$ONE" release+3
tagged commit -q --allow-empty -m two
TWO=$(git -C "$R" rev-parse HEAD)
refuse "a tag of another commit is refused" release_of "$TWO" release-1
has "and the STOP line names both" "$T/release.err" "is of the commit $ONE, not of $TWO"
same "a tag of an earlier commit does not make a later one a release" "$(release_of "$TWO" ""; echo $?)" "0"

# -- the package script's package form, its own function: which pledge has the key holder and the dialog built in ----------
echo "== package.sh: the package form of a release's pledge on a Mac"
package_form() (
  eval "$(grep '^MAC_HOLDER_ID=' "$PKG_SCRIPT")"
  eval "$(grep '^MAC_LIBEXEC=' "$PKG_SCRIPT")"
  eval "$(grep '^MAC_DIALOG=' "$PKG_SCRIPT")"
  eval "$(sed -n '/^package_form() {/,/^}/p' "$PKG_SCRIPT")"
  package_form "$@"
)
same "the pledge of a release on darwin has the holder and the dialog" "$(package_form darwin release-1 'pledge pact preserve')" \
  "de.c-it-work.procession.pledge.holder /usr/local/libexec/pledge/pledge-dialog"
same "a build of no release has none" "$(package_form darwin '' 'pledge pact preserve')" ""
same "a release without pledge has none" "$(package_form darwin release-1 'pact preserve')" ""
same "a release's pledge on Linux has none" "$(package_form linux release-1 'player pledge')" ""
preserve_form() (
  eval "$(sed -n '/^preserve_form() {/,/^}/p' "$PKG_SCRIPT")"
  preserve_form "$@"
)
same "the preserve of a release on darwin is built as one" "$(preserve_form darwin release-1 'pledge pact preserve')" "release-1"
same "a preserve of no release is not" "$(preserve_form darwin '' 'pledge pact preserve')" ""
same "a preserve for Linux is not" "$(preserve_form linux release-1 'player preserve')" ""
check "package.sh gives the build that value" grep -qF 'PRESERVE_PACKAGE_RELEASE=$PRESERVE_FORM cargo' "$PKG_SCRIPT"

# -- the package script's builds, its own function: preserve has its repository engine on Linux and on darwin ---------------
echo "== package.sh: preserve's engine"
build_of() (
  SYSTEM=$1
  eval "$(sed -n '/^spec() {/,/^}/p' "$PKG_SCRIPT")"
  spec "$2" || exit 9
  printf '%s\n' "$PKG ${FEATURES:-default}"
)
same "the_linux_archive_builds_preserve_with_its_engine" "$(build_of linux preserve)" "p-reserve engine-rustic"
same "the_darwin_archive_builds_preserve_with_its_engine" "$(build_of darwin preserve)" "p-reserve engine-rustic"

# -- overlay-run.sh: the release's test part in the guest ------------------------------------------------------------------
echo "== overlay-run.sh"
OVL=$CI/overlay-run.sh
BIC=$CI/../package/build-in-container.sh
check "overlay-run.sh --help" sh "$OVL" --help
refuse "overlay-run.sh refuses an option it does not know" sh "$OVL" --nonsense
refuse "overlay-run.sh refuses --cpus 0" sh "$OVL" --cpus 0
refuse "overlay-run.sh refuses --times of a word" sh "$OVL" --times many
refuse "overlay-run.sh refuses a commit that is none" sh "$OVL" --restic /bin/true --state "$T/ovl-state" no-such-commit-anywhere
# cargo_tests FILE: the cargo test commands of a script, in order, one line each, without what follows `||`.
cargo_tests() {
  awk '
    /^[[:space:]]*(echo|#)/ { next }
    /cargo test/ {
      cmd = $0
      while (cmd ~ /\\$/) { sub(/\\$/, "", cmd); getline nxt; cmd = cmd nxt }
      if (cmd ~ /--no-run/) next
      sub(/ *\|\|.*/, "", cmd); gsub(/[[:space:]]+/, " ", cmd); sub(/^ /, "", cmd)
      print cmd
    }' "$1"
}
cargo_tests "$BIC" > "$T/bic.cmds"
cargo_tests "$OVL" > "$T/ovl.cmds"
same "the container's script has the two test commands" "$(wc -l < "$T/bic.cmds" | tr -d ' ')" 2
same "overlay_run_runs_the_test_commands_of_build_in_container_in_its_order" "$(cat "$T/ovl.cmds")" "$(cat "$T/bic.cmds")"
# The verdict of a log. A green run, a run with a failed test and a crashed binary, a build error, a run cut short.
mklog() {  # mklog FILE RUN TOTAL WORKSPACE_RC ENGINE_RC BODY
  { [ "$2" = 1 ] && echo "overlay-run of x"; echo "==== run $2 of $3"; printf '%s\n' "$6"
    echo "STEP workspace-tests rc=$4 seconds=61"; echo "STEP engine-tests rc=$5 seconds=7"; } >> "$1"
}
GOODBODY='     Running unittests src/lib.rs (target/debug/deps/p_ledge-0123abcd)
test record::tests::fine ... ok
test result: ok. 1 passed; 0 failed
     Running tests/ui.rs (target/debug/deps/ui-4567ef)
test page::skipped_here ... ok
SKIPPED: no node
test result: ok. 1 passed; 0 failed'
BADBODY='     Running unittests src/lib.rs (target/debug/deps/p_ledge-0123abcd)
test record::tests::fine ... ok
test record::tests::a_second_serve ... FAILED
test result: FAILED. 1 passed; 1 failed
     Running unittests src/main.rs (target/debug/deps/pledge-89ab)
test crashes ... ok'
rm -f "$T/v1" "$T/v2" "$T/v3" "$T/v4"
mklog "$T/v1" 1 2 0 0 "$GOODBODY"; mklog "$T/v1" 2 2 0 0 "$GOODBODY"
sh "$OVL" --summarize "$T/v1" > "$T/v1.out"; same "a log of green runs is green (exit code)" "$?" 0
has "a green run says what it ran" "$T/v1.out" "RUN 1: green: 2 tests passed, 1 SKIPPED lines"
has "the last line of a green log" "$T/v1.out" "RESULT green: 2 of 2 runs green"
mklog "$T/v2" 1 2 0 0 "$GOODBODY"; mklog "$T/v2" 2 2 101 0 "$BADBODY"
sh "$OVL" --summarize "$T/v2" > "$T/v2.out"; same "a log with a failed test is red (exit code)" "$?" 1
has "the failed test is named with its binary" "$T/v2.out" "RUN 2: red: p_ledge record::tests::a_second_serve"
has "a binary that ended without a result is named" "$T/v2.out" "pledge (the test binary ended without a result)"
has "the last line names the test and its rate" "$T/v2.out" "RESULT red: 1 of 2 runs red; failed: p_ledge record::tests::a_second_serve in 1 of 2"
[ "$(tail -n 1 "$T/v2.out" | cut -c1-10)" = "RESULT red" ] && ok "the last line is the result" || bad "the last line is the result"
mklog "$T/v3" 1 1 101 0 "error[E0432]: unresolved import"
sh "$OVL" --summarize "$T/v3" > "$T/v3.out"; same "a build error is red" "$?" 1
has "a step that failed without a failed test is named" "$T/v3.out" "no failed test line (a build error?): workspace-tests"
printf 'overlay-run of x\n==== run 1 of 1\n     Running unittests src/lib.rs (target/debug/deps/p_ledge-0123abcd)\ntest a ... ok\ntest result: ok. 1 passed; 0 failed\n' > "$T/v4"
sh "$OVL" --summarize "$T/v4" > "$T/v4.out"; same "a run cut short is red" "$?" 1
has "a run cut short says so" "$T/v4.out" "the run did not reach the end of its two test steps"
# The verdict of repeats: every failed test with its rate and what its panic said, and a series' preamble belongs to no run.
PANICBODY='     Running unittests src/lib.rs (target/debug/deps/p_act-0123abcd)
test reload::waits ... FAILED

successes:

---- reload::quiet stdout ----
thread '"'"'reload::quiet'"'"' (7) panicked at src/quiet.rs:1:1:
expected by the test

failures:

---- reload::waits stdout ----
thread '"'"'reload::waits'"'"' (8) panicked at crates/p-act/src/reload.rs:42:5:
assertion `left == right` failed: said once
  left: 3

failures:
    reload::waits

test result: FAILED. 0 passed; 1 failed'
rm -f "$T/v5"
echo "==== series 1: repeats 1 to 2, CPUs 0,1" >> "$T/v5"
mklog "$T/v5" 1 3 101 0 "$PANICBODY"; mklog "$T/v5" 2 3 0 0 "$GOODBODY"
echo "==== series 2: repeats 3 to 3, CPUs 2,3" >> "$T/v5"; echo "STOP: a line before the first repeat of a series" >> "$T/v5"
mklog "$T/v5" 3 3 101 0 "$PANICBODY"
sh "$OVL" --summarize "$T/v5" > "$T/v5.out"; same "repeats with a failed test are red" "$?" 1
has "a_failed_repeat_is_listed_with_its_rate_and_its_panic_line" "$T/v5.out" "FAILED p_act reload::waits: in 2 of 3: crates/p-act/src/reload.rs:42:5: assertion \`left == right\` failed: said once"
hasnot "a passing test's panic is no failure" "$T/v5.out" "expected by the test"
has "the repeat between two red ones is green" "$T/v5.out" "RUN 2: green"
printf '==== run 1 of 1\n     Running unittests src/lib.rs (target/debug/deps/p_act-0a)\ntest hangs has been running for over 60 seconds\nSTEP workspace-tests rc=124 seconds=2400\nSTEP engine-tests rc=0 seconds=7\n' > "$T/v6"
sh "$OVL" --summarize "$T/v6" > "$T/v6.out"; same "a step ended at its limit is red" "$?" 1
has "the test that did not end is named" "$T/v6.out" "a test step was ended at its time limit; still running: hangs"
refuse "overlay-run.sh refuses --jobs without --repeat" sh "$OVL" --jobs 2
refuse "overlay-run.sh refuses --repeat beside --times" sh "$OVL" --repeat 2 --times 2
# What the namespace makes, on a real kernel: a --no-tests run clones the commit and tests nothing. Skipped where this
# account cannot make a user namespace; the strict switch OVERLAY_RUN_REQUIRE=1 turns that into a failure.
# The stand-in uname above says Darwin: this part runs with the real one.
REALPATH=$PATH
case "$PATH" in "$BIN":*) REALPATH=${PATH#"$BIN":} ;; esac
if [ "$(PATH=$REALPATH uname -s)" = Linux ] && [ -n "${HOME:-}" ] && [ -d "$HOME/.cargo/registry" ] && [ -d "$HOME/.rustup/toolchains" ]; then
  OSTATE=${XDG_CACHE_HOME:-$HOME/.cache}/procession-overlay-run-test.$$
  if PATH=$REALPATH sh "$OVL" --no-tests --restic /bin/true --state "$OSTATE" HEAD > "$T/ovl.out" 2>&1; then
    OLOG=$(sed -n 's/^log: //p' "$T/ovl.out")
    has "the root is an overlay" "$OLOG" "file system of /: overlayfs"
    has "the work is on an overlay" "$OLOG" "file system of /work/procession: overlayfs"
    has "the account is builder, uid 1000" "$OLOG" "account: uid=1000(builder)"
    has "no capability is left" "$OLOG" "capabilities: 0000000000000000 effective, 0000000000000000 bounding"
    has "the umask is the account's" "$OLOG" "umask 0002"
    has "the environment holds nothing of the session" "$OLOG" "environment: CARGO_HOME HOME LOGNAME"
    hasnot "no TMPDIR of the agent" "$OLOG" "TMPDIR"
    has "the commit is cloned" "$OLOG" "commit: $(git -C "$CI" rev-parse HEAD)"
    has "the open-file limits are printed" "$OLOG" "open files: soft"
    has "nothing of the guest's /usr/local is in the run" "$OLOG" "/usr/local/bin: restic "
    gone "a run leaves no directory of its own but the log" "$OSTATE"/run.*
    present "the log stays" "$OLOG"
  else
    if [ "${OVERLAY_RUN_REQUIRE:-}" = 1 ]; then bad "overlay-run.sh --no-tests failed"; else echo "SKIPPED: overlay-run.sh --no-tests could not run here (no user namespace?)"; fi
    sed 's/^/    | /' "$T/ovl.out"
  fi
  [ ! -d "$OSTATE" ] || { chmod -R u+rwX "$OSTATE"; rm -rf "${OSTATE:?}"; }
else
  echo "SKIPPED: overlay-run.sh in a namespace: not Linux, or no Rust toolchain under HOME"
fi

echo
if [ "$FAILED" = 0 ]; then echo "ALL PASSED ($COUNT checks). None of them ran a container."; else echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; fi
