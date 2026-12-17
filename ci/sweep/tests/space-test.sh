#!/bin/sh
# a_sweep_stops_before_it_fills_the_disk: where the filesystem of cargo's target directory has less free space than the floor
# (SWEEP_MIN_FREE_GB), the sweep prints the target's size and the free space, then one line STOP that names the directory and
# the command that cleans it (cargo clean --target-dir DIR), and exits 2 before its first step: no step line, no call of
# cargo, and nothing deleted in the target. Over the floor it prints the same first line and runs. The free space is read
# from a stand-in for df that answers what the test says. Prints `ok` or `FAIL` for each thing, exit 1 if any failed.
cd "$(dirname "$0")/../../.." || exit 2
sweep="$PWD/ci/sweep/sweep.sh"
d=$(mktemp -d "${TMPDIR:-/tmp}/space-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 60
ulimit -f 20000
failed=0
name=a_sweep_stops_before_it_fills_the_disk

# A repository of this test: the sweep, its first look and one flow test, which is the step the sweep runs (--step flow-tests).
R=$d/repo
mkdir -p "$R/ci/sweep" "$R/ci/hand-test/tests" "$R/crates/c/mac/hand-test/tests" "$d/tmp" "$d/bin" "$d/target" || exit 2
cp "$sweep" "$R/ci/sweep/sweep.sh" || exit 2
cp "${sweep%/*}/tmpdir-check.sh" "$R/ci/sweep/tmpdir-check.sh" || exit 2
printf '#!/bin/sh\necho "ok-test: all as expected"\n' > "$R/ci/hand-test/tests/ok-test.sh"
printf '#!/bin/sh\necho "ok2-test: all as expected"\n' > "$R/crates/c/mac/hand-test/tests/ok2-test.sh"
chmod 0755 "$d/tmp"
echo kept > "$d/target/marker"
g() { git -C "$R" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2
# The stand-ins: df answers FAKE_FREE_KB as the free space whatever it is asked about; cargo only records that it was called.
cat > "$d/bin/df" <<'STUB'
#!/bin/sh
echo "Filesystem 1024-blocks Used Available Capacity Mounted on"
echo "stand-in 900000000 0 $FAKE_FREE_KB 0% /"
STUB
cat > "$d/bin/cargo" <<'STUB'
#!/bin/sh
echo "$*" >> "$FAKE_CARGO_LOG"
exit 1
STUB
chmod 0755 "$d/bin/df" "$d/bin/cargo"

expect() {
  what=$1
  shift
  if "$@"; then echo "ok   $name: $what"; else echo "FAIL $name: $what"; failed=1; fi
}
# sweep FREE-KB [FLOOR-GB]: the sweep's step flow-tests with that free space; its output in $d/out, its exit in $rc.
sweep_with() {
  : > "$d/cargo.log"
  env PATH="$d/bin:$PATH" FAKE_FREE_KB=$1 FAKE_CARGO_LOG="$d/cargo.log" ${2:+SWEEP_MIN_FREE_GB=$2} \
    TMPDIR="$d/tmp" CARGO_TARGET_DIR="$d/target" sh -c 'cd "$1" && sh ci/sweep/sweep.sh --step flow-tests' sh "$R" \
    > "$d/out" 2>&1 < /dev/null
  rc=$?
}

# 20 GB free, floor 30 GB: stopped before any step.
sweep_with 20971520 30
expect "under the floor it exits 2" test "$rc" = 2
expect "it prints the target's size and the free space" grep -q "^target: 0.0 GB in $d/target; free: 20.0 GB on its filesystem, floor 30 GB" "$d/out"
expect "it names the directory and the command" grep -qF "STOP: 20.0 GB are free on the filesystem of $d/target, under the floor of 30 GB" "$d/out"
expect "the command is cargo clean for that directory" grep -qF "with: cargo clean --target-dir $d/target" "$d/out"
expect "no step ran" sh -c '! grep -q " exit " "$1"' sh "$d/out"
expect "cargo was not called" test ! -s "$d/cargo.log"
expect "nothing was deleted in the target" test -f "$d/target/marker"
# The floor is a setting: the same free space passes a floor of 10 GB, and then the step runs.
sweep_with 20971520 10
expect "over the floor it exits 0" test "$rc" = 0
expect "over the floor it prints the first line" grep -q "^target: 0.0 GB in $d/target; free: 20.0 GB on its filesystem, floor 10 GB" "$d/out"
expect "over the floor the step runs" grep -q '^flow-ci-ok exit 0$' "$d/out"
expect "over the floor there is no STOP" sh -c '! grep -q "^STOP" "$1"' sh "$d/out"
[ "$failed" = 0 ] || sed 's/^/  | /' "$d/out"
exit "$failed"
