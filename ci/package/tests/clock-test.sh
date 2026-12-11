#!/bin/sh
# a_release_build_cannot_move_its_clock: package.sh of this checkout, with the real cargo, in a small workspace of this
# test that has every package a release ships and a package of the test's own named tokio with the feature test-util. As
# a dev-dependency the feature passes; among the normal dependencies of a shipped package it is refused. Prints `ok` or
# `FAIL` for each, exit 1 if any failed. Needs git and cargo; nothing is fetched and nothing is built.
cd "$(dirname "$0")/../../.." || exit 2
package="$PWD/ci/package/package.sh"
d=$(mktemp -d "${TMPDIR:-/tmp}/clock-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 300
ulimit -f 400000
failed=0

# crate NAME FEATURES [LINES...]: a crate of the small workspace. Its tokio has FEATURES among the normal dependencies
# (as TOML's list takes them, '' for none) and test-util as a dev-dependency; LINES follow in its manifest.
crate() {
  name=$1 normal=$2
  shift 2
  mkdir -p "$d/repo/crates/$name/src" || exit 2
  printf '%s\n' '[package]' "name = \"$name\"" 'version = "0.0.0"' 'edition = "2021"' \
    '[dependencies]' "tokio = { path = \"../../tokio\", features = [$normal] }" \
    '[dev-dependencies]' 'tokio = { path = "../../tokio", features = ["test-util"] }' "$@" > "$d/repo/crates/$name/Cargo.toml"
  : > "$d/repo/crates/$name/src/lib.rs"
}
# shipped: every shipped package as it should be, with the features the release builds it with.
shipped() {
  for n in p-age p-orter p-ledge p-robe p-rover p-usher p-lace p-lumber p-ermit-py; do crate "$n" ''; done
  crate p-layer '' '[features]' 'service = []'
  crate p-act '' '[features]' 'pact = []' 'pact-tls = []'
  crate p-reserve '' '[features]' 'engine-rustic = []'
}
lock() { (cd "$d/repo" && cargo generate-lockfile --offline -q) || exit 2; }
expect() {
  what="a_release_build_cannot_move_its_clock: $1"
  shift
  if "$@" > /dev/null 2>&1; then echo "ok   $what"; else echo "FAIL $what"; failed=1; cat "$d/run.log"; fi
}
check() { sh "$d/repo/ci/package/package.sh" --check-clock --offline > "$d/run.log" 2>&1; rc=$?; }
# refused PACKAGE WHAT: the check of the workspace as it is now fails and names PACKAGE.
refused() {
  lock
  check
  expect "$2 is refused (exit $rc)" [ "$rc" -eq 1 ]
  expect "$2: the line names $1" grep -q "^FAIL: $1 has tokio's feature test-util" "$d/run.log"
}

mkdir -p "$d/repo/ci/package" "$d/repo/tokio/src" "$d/repo/crates/helper/src" || exit 2
cp "$package" "$d/repo/ci/package/package.sh" || exit 2
printf '%s\n' '[workspace]' 'resolver = "3"' 'members = ["crates/*", "tokio"]' > "$d/repo/Cargo.toml"
printf '%s\n' '[package]' 'name = "tokio"' 'version = "1.0.0"' 'edition = "2021"' '[features]' 'test-util = []' \
  > "$d/repo/tokio/Cargo.toml"
: > "$d/repo/tokio/src/lib.rs"
# A member that ships nothing and turns the feature on: no shipped package depends on it yet.
printf '%s\n' '[package]' 'name = "helper"' 'version = "0.0.0"' 'edition = "2021"' \
  '[dependencies]' 'tokio = { path = "../../tokio", features = ["test-util"] }' > "$d/repo/crates/helper/Cargo.toml"
: > "$d/repo/crates/helper/src/lib.rs"

shipped
lock
check
expect "the feature as a dev-dependency passes (exit $rc)" [ "$rc" -eq 0 ]

shipped; crate p-age '"test-util"'
refused p-age "the feature in a normal dependency"
shipped; crate p-lumber '' '[dependencies.helper]' 'path = "../helper"'
refused p-lumber "the feature turned on through another crate"
shipped; crate p-ledge '' '[target.'"'"'cfg(target_os = "macos")'"'"'.dependencies]' 'tokio = { path = "../../tokio", features = ["test-util"] }'
refused p-ledge "the feature for the Mac targets only"
shipped; crate p-ermit-py '"test-util"'
refused p-ermit-py "the feature in the wheel's package"
shipped; crate p-act '' '[features]' 'pact = []' 'pact-tls = ["tokio/test-util"]'
refused p-act "the feature behind one the release builds with"

# The packaging itself, of that last workspace: it refuses before it builds.
g() { git -C "$d/repo" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2
CARGO_TARGET_DIR="$d/target" sh "$d/repo/ci/package/package.sh" --offline --out "$d/out" pact > "$d/run.log" 2>&1
rc=$?
expect "package.sh refuses to package it (exit $rc)" [ "$rc" -eq 1 ]
expect "package.sh says why" grep -q "^FAIL: p-act has tokio's feature test-util" "$d/run.log"
expect "package.sh has built nothing" sh -c '! grep -q "^== cargo build" "$1"' sh "$d/run.log"
exit $failed
