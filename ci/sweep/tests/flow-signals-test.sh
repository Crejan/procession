#!/bin/sh
# a_flow_test_gives_the_same_result_with_signals_ignored_at_its_start: the sweep of this checkout starts every flow test with
# INT, HUP, QUIT, TERM and PIPE ignored (a background job starts so with INT and QUIT, a job under nohup with HUP too), and
# a test is green all the same because it gives itself their default first (signals_default). The sweep's step flow-tests
# runs, in a repository of this test, a flow test that has that call and one that has not. The one that has not must be red,
# which shows the start: if the sweep ran it with the signals at their default it would be green and this test red. Prints
# `ok` or `FAIL` for each thing, exit 1 if any failed. Needs git and perl.
cd "$(dirname "$0")/../../.." || exit 2
sweep="$PWD/ci/sweep/sweep.sh"
helper="$PWD/ci/hand-test/tests/time-limit.sh"
d=$(mktemp -d "${TMPDIR:-/tmp}/flow-signals-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 60
ulimit -f 20000
failed=0

R=$d/repo
mkdir -p "$R/ci/sweep" "$R/ci/hand-test/tests" "$R/crates/c/mac/hand-test/tests" "$d/tmp" || exit 2
cp "$sweep" "$R/ci/sweep/sweep.sh" || exit 2
cp "$helper" "$R/ci/hand-test/tests/time-limit.sh" || exit 2
# The program under test sends INT to itself. With the default it is ended and says nothing; with INT ignored it goes on.
cat > "$R/ci/hand-test/tests/with-call-test.sh" <<'STUB'
#!/bin/sh
HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
. "$HERE/time-limit.sh" || exit 2
signals_default "$@"
out=$(sh -c 'kill -INT $$; echo survived')
[ -z "$out" ] || { echo "FAIL: INT was ignored at the start"; exit 1; }
echo "with-call-test: all as expected"
STUB
cat > "$R/crates/c/mac/hand-test/tests/without-call-test.sh" <<'STUB'
#!/bin/sh
out=$(sh -c 'kill -INT $$; echo survived')
[ -z "$out" ] || { echo "FAIL: INT was ignored at the start"; exit 1; }
echo "without-call-test: all as expected"
STUB
g() { git -C "$R" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2

expect() {
  what=$1
  shift
  if "$@"; then echo "ok   $what"; else echo "FAIL $what"; failed=1; fi
}
# From a start with INT and HUP at their default: where the sweep passed them on as it got them, both would be green.
env TMPDIR="$d/tmp" sh "$R/ci/sweep/sweep.sh" --step flow-tests > "$d/sweep.log" 2>&1 < /dev/null
expect "the test with the call is green" grep -q '^flow-ci-with-call exit 0$' "$d/sweep.log"
expect "the test without it is red: the sweep started it with INT ignored" grep -q '^flow-c-without-call exit 1$' "$d/sweep.log"
expect "its red line says why" grep -q 'FAIL: INT was ignored at the start' "$d/sweep.log"
[ "$failed" = 0 ] || sed 's/^/  | /' "$d/sweep.log"
exit $failed
