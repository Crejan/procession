#!/bin/sh
# The step the_workspace_compiles_for_a_mac: the Rust of the workspace type-checks for a Mac (aarch64-apple-darwin), which
# is what step 3 of ci/package/mac-dry-run.sh compiles on the runner's Mac (build-mac.sh --compile-only): every test program
# of the workspace, and the programs of the Mac archive (pledge, pact, preserve and its helper) with the features
# ci/package/package.sh gives them. A Linux-only item without its target gate (a libc name that macOS lacks) is red here,
# as it is there. On a Mac the build and its tests are that check, and this script says nothing.
#
#   sh ci/sweep/mac-check.sh
#
# Exit 0 green, not applicable, or SKIPPED (no rustup, or the target is not installed: nothing is fetched or installed, and the
# line says SKIPPED); 1 red (cargo's errors are printed).
#
# What it shows: cargo check, so every error of the Rust front end (names, types, borrows, cfg gates, feature gates) of the
# crates for that target. What it does not: code generation and linking, the C of build scripts (a crate whose build script
# compiles C, ring, gets a stand-in compiler that writes an empty object, so its C is not compiled and a fault in it, or in
# how the crate links it, shows only on a Mac), mac/owner.m and the other Objective-C of p-reserve, everything Swift (the key
# holder, its dialog, the apps under mac/apps), package.sh's own steps, the wheel (maturin), and what a Mac's SDK headers
# change in a build script's probe of the system.
# It needs the registry's crates of that target in cargo's cache (`cargo fetch --locked` brings them) and never downloads.
cd "$(dirname "$0")/../.." || exit 2
[ "$(uname -s)" != Darwin ] || exit 0
target=aarch64-apple-darwin
if ! command -v rustup > /dev/null 2>&1; then
  echo "the_workspace_compiles_for_a_mac SKIPPED: rustup is not on the PATH, so the installed targets are unknown"
  exit 0
fi
if ! rustup target list --installed 2> /dev/null | grep -qx "$target"; then
  echo "the_workspace_compiles_for_a_mac SKIPPED: the target $target is not installed (rustup target add $target)"
  exit 0
fi
stubs=$(mktemp -d "${TMPDIR:-/tmp}/mac-check.XXXXXX") || exit 2
trap 'rm -rf "${stubs:?}"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
# cc-rs asks for a compiler for a Mac and the guest has none: an object file with nothing in it takes its place, and an empty
# archive. cargo check links nothing.
cat > "$stubs/cc" << 'STUB'
#!/bin/sh
out=
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out=$2; shift ;; esac
  shift
done
[ -z "$out" ] || : > "$out"
exit 0
STUB
cat > "$stubs/ar" << 'STUB'
#!/bin/sh
: > "$2"
exit 0
STUB
chmod +x "$stubs/cc" "$stubs/ar" || exit 2
CC_aarch64_apple_darwin=$stubs/cc AR_aarch64_apple_darwin=$stubs/ar
export CC_aarch64_apple_darwin AR_aarch64_apple_darwin
rc=0
# What the tests of step 2 compile: the workspace's libraries, programs, tests and examples, with the test features the
# workspace round of the sweep turns on.
cargo check --workspace --all-targets --locked --offline --target "$target" --features p-layer/service-tests || rc=1
# What package.sh builds for a Mac (DARWIN_BINS and spec()), with their release features.
cargo check -p p-ledge -p p-act -p p-reserve --bins --locked --offline --target "$target" \
  --features p-act/pact,p-act/pact-tls,p-reserve/engine-rustic || rc=1
[ "$rc" -eq 0 ] || echo "the_workspace_compiles_for_a_mac: red: the errors above are the compiler's for $target"
exit "$rc"
