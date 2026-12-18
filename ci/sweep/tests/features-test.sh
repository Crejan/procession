#!/bin/sh
# the_landing_check_runs_every_test_of_a_changed_crate_that_the_release_runs: the sweep of this checkout runs its
# landing check, with the real cargo, in a small workspace of this test. There the crate `guarded` has tests behind a
# feature that only another crate's dev-dependency turns on: one in its library, and a test target that requires the
# feature. Only `guarded` changes. The workspace test round runs both, so the landing check has to. Prints `ok` or
# `FAIL` for each, exit 1 if any failed. Needs git, cargo and clippy; nothing is fetched.
cd "$(dirname "$0")/../../.." || exit 2
sweep="$PWD/ci/sweep/sweep.sh"
d=$(mktemp -d "${TMPDIR:-/tmp}/features-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 300
ulimit -f 400000
failed=0

# crate NAME [LINES...]: a crate of the small workspace, with LINES after the package's table in its manifest.
crate() {
  name=$1
  shift
  mkdir -p "$d/repo/crates/$name/src" || exit 2
  printf '%s\n' '[package]' "name = \"$name\"" 'version = "0.0.0"' 'edition = "2021"' "$@" > "$d/repo/crates/$name/Cargo.toml"
  echo "// $name" > "$d/repo/crates/$name/src/lib.rs"
}
mkdir -p "$d/repo/ci/sweep" "$d/repo/ci/package" "$d/tmp" || exit 2
printf '%s\n' '[workspace]' 'resolver = "3"' 'members = ["crates/*"]' > "$d/repo/Cargo.toml"
crate guarded '[features]' 'extra = []' '[[test]]' 'name = "needs_extra"' 'required-features = ["extra"]'
crate other '[dev-dependencies]' 'guarded = { path = "../guarded", features = ["extra"] }'
# The sweep's workspace round names a feature of p-layer.
crate p-layer '[features]' 'service-tests = []'
printf '%s\n' '#[cfg(all(test, feature = "extra"))]' 'mod tests {' '    #[test]' '    fn in_the_library() {}' '}' \
  > "$d/repo/crates/guarded/src/lib.rs"
mkdir "$d/repo/crates/guarded/tests" || exit 2
printf '%s\n' '#[test]' 'fn in_its_own_target() {}' > "$d/repo/crates/guarded/tests/needs_extra.rs"
: > "$d/repo/ci/clippy-sets.txt"
# The sweep's step clock runs the package script, which here has no release to check (ci/package/tests/clock-test.sh).
echo 'exit 0' > "$d/repo/ci/package/package.sh"
# And the step the_workspace_compiles_for_a_mac, whose script names crates this workspace does not have (its own check is the step).
echo 'exit 0' > "$d/repo/ci/sweep/mac-check.sh"
cp "$sweep" "$d/repo/ci/sweep/sweep.sh" || exit 2
cp "${sweep%/*}/tmpdir-check.sh" "$d/repo/ci/sweep/tmpdir-check.sh" || exit 2
cp "${sweep%/*}/dependents.py" "$d/repo/ci/sweep/dependents.py" || exit 2
cp "${sweep%/*}/par-test.py" "$d/repo/ci/sweep/par-test.py" || exit 2
# The landing check also holds how tests wait: its script, with a list that names nothing.
cp "${sweep%/*}/waits.py" "$d/repo/ci/sweep/waits.py" && : > "$d/repo/ci/sweep/waits.list" || exit 2
# And what a script sets before a function call: its script.
cp "${sweep%/*}/shell-settings.py" "$d/repo/ci/sweep/shell-settings.py" || exit 2
# And where tests can reach the person's state: its script, with a list that names nothing.
cp "${sweep%/*}/state.py" "$d/repo/ci/sweep/state.py" && : > "$d/repo/ci/sweep/state.list" || exit 2
(cd "$d/repo" && cargo generate-lockfile --offline -q) || exit 2
g() { git -C "$d/repo" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2
echo '// changed' >> "$d/repo/crates/guarded/src/lib.rs"

env SWEEP_MIN_FREE_GB=0 TMPDIR="$d/tmp" CARGO_TARGET_DIR="$d/target" sh "$d/repo/ci/sweep/sweep.sh" --since HEAD > "$d/sweep.log" 2>&1
rc=$?
expect() {
  what=$1
  shift
  if "$@" > /dev/null 2>&1; then echo "ok   $what"; else echo "FAIL $what"; failed=1; fi
}
expect "the landing check is green (found $rc)" [ "$rc" -eq 0 ]
expect "only guarded counts as changed" grep -qx 'changed crates: guarded' "$d/sweep.log"
expect "the library's test behind the feature runs" grep -qx 'test tests::in_the_library ... ok' "$d/tmp/sweep/test.log"
expect "the test target that requires the feature runs" grep -qx 'test in_its_own_target ... ok' "$d/tmp/sweep/test.log"
[ "$failed" -eq 0 ] || cat "$d/sweep.log"
exit $failed
