#!/bin/sh
# a_change_to_a_crate_runs_the_tests_of_what_depends_on_it: the sweep of this checkout runs its landing check, with the
# real cargo, in a small workspace of this test. There `base` changes; `mid` depends on it, `leaf` only through `mid` and
# only as a dev-dependency, and `alone` not at all. The tests of base, mid and leaf run, those of alone do not. Prints
# `ok` or `FAIL` for each, exit 1 if any failed. Needs git, cargo and clippy; nothing is fetched.
cd "$(dirname "$0")/../../.." || exit 2
sweep="$PWD/ci/sweep/sweep.sh"
sweep_dir=${sweep%/*}
d=$(mktemp -d "${TMPDIR:-/tmp}/dependents-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 300
ulimit -f 400000
failed=0

# crate NAME [LINES...]: a crate of the small workspace with one test, `in_NAME`, and LINES after the package's table.
crate() {
  name=$1 fn=$(echo "$1" | tr - _)
  shift
  mkdir -p "$d/repo/crates/$name/src" || exit 2
  printf '%s\n' '[package]' "name = \"$name\"" 'version = "0.0.0"' 'edition = "2021"' "$@" > "$d/repo/crates/$name/Cargo.toml"
  printf '%s\n' '#[cfg(test)]' 'mod tests {' '    #[test]' "    fn in_$fn() {}" '}' > "$d/repo/crates/$name/src/lib.rs"
}
mkdir -p "$d/repo/ci/sweep" "$d/repo/ci/package" "$d/tmp" || exit 2
printf '%s\n' '[workspace]' 'resolver = "3"' 'members = ["crates/*"]' > "$d/repo/Cargo.toml"
crate base
crate mid '[dependencies]' 'base = { path = "../base" }'
crate leaf '[dev-dependencies]' 'mid = { path = "../mid" }'
crate alone
# The sweep's workspace round names a feature of p-layer.
crate p-layer '[features]' 'service-tests = []'
: > "$d/repo/ci/clippy-sets.txt"
# The sweep's step clock runs the package script, which here has no release to check (ci/package/tests/clock-test.sh).
echo 'exit 0' > "$d/repo/ci/package/package.sh"
# And the step the_workspace_compiles_for_a_mac, whose script names crates this workspace does not have (its own check is the step).
echo 'exit 0' > "$d/repo/ci/sweep/mac-check.sh"
cp "$sweep" "$d/repo/ci/sweep/sweep.sh" || exit 2
cp "${sweep%/*}/tmpdir-check.sh" "$d/repo/ci/sweep/tmpdir-check.sh" || exit 2
cp "${sweep%/*}/dependents.py" "$d/repo/ci/sweep/dependents.py" || exit 2
cp "${sweep%/*}/par-test.py" "$d/repo/ci/sweep/par-test.py" || exit 2
# The landing check also holds how tests wait, what a script sets before a function call and where tests can reach the
# person's state: their scripts, with lists that name nothing.
cp "${sweep%/*}/waits.py" "$d/repo/ci/sweep/waits.py" && : > "$d/repo/ci/sweep/waits.list" || exit 2
cp "${sweep%/*}/shell-settings.py" "$d/repo/ci/sweep/shell-settings.py" || exit 2
cp "${sweep%/*}/state.py" "$d/repo/ci/sweep/state.py" && : > "$d/repo/ci/sweep/state.list" || exit 2
(cd "$d/repo" && cargo generate-lockfile --offline -q) || exit 2
g() { git -C "$d/repo" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2
echo '// changed' >> "$d/repo/crates/base/src/lib.rs"

env SWEEP_MIN_FREE_GB=0 TMPDIR="$d/tmp" CARGO_TARGET_DIR="$d/target" sh "$d/repo/ci/sweep/sweep.sh" --since HEAD > "$d/sweep.log" 2>&1
rc=$?
expect() {
  what=$1
  shift
  if "$@" > /dev/null 2>&1; then echo "ok   $what"; else echo "FAIL $what"; failed=1; fi
}
log="$d/tmp/sweep/test.log"
expect "the landing check is green (found $rc)" [ "$rc" -eq 0 ]
expect "only base counts as changed" grep -qx 'changed crates: base' "$d/sweep.log"
expect "the test of the changed crate runs" grep -qx 'test tests::in_base ... ok' "$log"
expect "the test of a crate that depends on it runs" grep -qx 'test tests::in_mid ... ok' "$log"
expect "the test of a crate that depends on it through another, as a dev-dependency, runs" \
  grep -qx 'test tests::in_leaf ... ok' "$log"
expect "the test of a crate that does not depend on it does not run" sh -c '! grep -q in_alone "$1"' sh "$log"

# a_lock_change_tests_only_the_crates_that_reach_a_changed_package: `dependents.py --lock-since` on lock files made here. `app`
# reaches `deep` through `mid`, `tool` only `leaf`, `alone` nothing. The lock then has deep at another version: app only. Then
# tool's own entry has one more dependency: tool only. Then nothing changed: none.
mkdir -p "$d/lock" || exit 2
lock() {
  deep=$1 extra=$2
  printf '%s\n' 'version = 4' '' \
    '[[package]]' 'name = "alone"' 'version = "0.0.0"' '' \
    '[[package]]' 'name = "app"' 'version = "0.0.0"' 'dependencies = [' ' "mid",' ']' '' \
    '[[package]]' 'name = "deep"' "version = \"$deep\"" 'source = "registry+https://example.invalid/index"' '' \
    '[[package]]' 'name = "leaf"' 'version = "1.0.0"' 'source = "registry+https://example.invalid/index"' '' \
    '[[package]]' 'name = "mid"' 'version = "1.0.0"' 'source = "registry+https://example.invalid/index"' 'dependencies = [' ' "deep",' ']' '' \
    '[[package]]' 'name = "tool"' 'version = "0.0.0"' 'dependencies = [' ' "leaf",' $extra ']' > "$d/lock/Cargo.lock"
}
lg() { git -C "$d/lock" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
lock 1.0.0 && lg init -q && lg add . && lg commit -qm start || exit 2
lock 1.0.1
got=$(cd "$d/lock" && python3 "$sweep_dir/dependents.py" --lock-since HEAD)
expect "a package of the lock at another version: the crate that reaches it, and no other" [ "$got" = app ]
lock 1.0.0 '"mid",'
got=$(cd "$d/lock" && python3 "$sweep_dir/dependents.py" --lock-since HEAD)
expect "a crate whose own entry in the lock changed: that crate" [ "$got" = tool ]
lock 1.0.0
got=$(cd "$d/lock" && python3 "$sweep_dir/dependents.py" --lock-since HEAD)
expect "an unchanged lock: no crate" [ -z "$got" ]
[ "$failed" -eq 0 ] || cat "$d/sweep.log"
exit $failed
