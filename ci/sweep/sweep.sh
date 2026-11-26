#!/bin/sh
# Sweep of the checkout this script lies in: build, tests under three umasks, clippy, p-act guard.
cd "$(dirname "$0")/../.." || exit 2
out="$TMPDIR/sweep"
mkdir -p "$out"
git log --oneline -1
date
cargo build --workspace --offline --all-targets > "$out/build.log" 2>&1
echo "build exit $?"
grep -E '^error' "$out/build.log" | head -20
# The service of p-layer is behind a feature that no workspace build turns on.
cargo build -p p-layer --offline --all-targets --features service-tests > "$out/build-player-service.log" 2>&1
echo "build player-service exit $?"
grep -E '^error' "$out/build-player-service.log" | head -20
# The repository engine of p-reserve and its tests are behind features that no workspace build turns on. The engine tests
# need `restic` on the PATH (PRESERVE_TESTS_STRICT makes its absence a failure).
reserve="-p p-reserve-core -p p-reserve --features p-reserve-core/testing,p-reserve/engine-rustic"
cargo build $reserve --offline --all-targets > "$out/build-reserve-engine.log" 2>&1
echo "build reserve-engine exit $?"
grep -E '^error' "$out/build-reserve-engine.log" | head -20
# APFS cannot hold file names that are not UTF-8: on a Mac those tests are left out, ci/linux runs them.
reserve_skip=
[ "$(uname -s)" = Darwin ] && reserve_skip="--skip names_that_are_not_utf8"
# Left out: PACT_REQUIRE_TCP, P_ERMIT_REQUIRE_PTY, PLEDGE_REQUIRE_SSHD (no TCP bind, pty or sshd in a Mac sandbox),
# PUSHER_TESTS_STRICT (Linux only, needs CAP_SYS_NICE).
strict="PLAYER_TESTS_STRICT=1 PLACE_TESTS_STRICT=1 PRESERVE_TESTS_STRICT=1"
for m in 022 002 077; do
  ( umask $m; env $strict cargo test --workspace --offline --no-fail-fast > "$out/test-$m.log" 2>&1; echo "umask $m exit $?" )
  grep -E 'FAILED|^error|panicked at' "$out/test-$m.log" | head -30
  ( umask $m; env $strict cargo test -p p-layer --offline --no-fail-fast --features service-tests > "$out/test-player-service-$m.log" 2>&1; echo "umask $m player-service exit $?" )
  grep -E 'FAILED|^error|panicked at' "$out/test-player-service-$m.log" | head -30
  ( umask $m; env $strict cargo test $reserve --offline --no-fail-fast -- $reserve_skip > "$out/test-reserve-engine-$m.log" 2>&1; echo "umask $m reserve-engine exit $?" )
  grep -E 'FAILED|^error|panicked at' "$out/test-reserve-engine-$m.log" | head -30
done
cargo clippy --workspace --all-targets --offline -- -D warnings > "$out/clippy.log" 2>&1
echo "clippy exit $?"
grep -E '^(error|warning)' "$out/clippy.log" | sort | uniq -c | head -20
cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order > "$out/guard.log" 2>&1
echo "guard exit $?"
grep -E 'FAILED|^error' "$out/guard.log" | head
# Clippy per feature set of ci/clippy-sets.txt: a workspace run unifies features and hides what shows with one set only.
sets=0
: > "$out/clippy-sets.log"
[ -f ci/clippy-sets.txt ] || { sets=1; echo "clippy-sets: ci/clippy-sets.txt is missing"; }
while IFS='|' read -r c f; do
  case "$c" in ''|'#'*) continue ;; esac
  echo "== $c [$f]" >> "$out/clippy-sets.log"
  cargo clippy -p "$c" --offline --all-targets $f -- -D warnings < /dev/null >> "$out/clippy-sets.log" 2>&1 || { sets=1; echo "clippy set failed: $c [$f]"; }
done < ci/clippy-sets.txt
echo "clippy-sets exit $sets"
# Linux-only code type-checked on a non-Linux host (on Linux the native build covers it).
# Absent: crates with a C build script in their dependency tree, which needs a C cross compiler (ring: p-usher with
# default features, p-ledge, p-age, p-robe, p-act, p-lace; libsqlite3-sys: p-lace).
linux_target=aarch64-unknown-linux-gnu
linux_crates="p-roc p-rover p-ermit p-reserve-core p-reserve p-reserve-gui p-usher:--no-default-features p-lumber p-layer"
if [ "$(uname -s)" = Linux ]; then
  :
elif ! command -v rustup > /dev/null 2>&1; then
  echo "linux-check SKIPPED: rustup is not on the PATH, so the installed targets are unknown"
elif ! rustup target list --installed 2>/dev/null | grep -qx "$linux_target"; then
  echo "linux-check SKIPPED: the target $linux_target is not installed (rustup target add $linux_target)"
else
  linux=0
  : > "$out/linux-check.log"
  for c in $linux_crates; do
    p=${c%%:*}; f=
    case "$c" in *:*) f=${c#*:} ;; esac
    echo "== $p [$f]" >> "$out/linux-check.log"
    cargo check -p "$p" --offline --all-targets --target "$linux_target" $f >> "$out/linux-check.log" 2>&1 || { linux=1; echo "linux check failed: $p [$f]"; }
    cargo clippy -p "$p" --offline --all-targets --target "$linux_target" $f -- -D warnings >> "$out/linux-check.log" 2>&1 || { linux=1; echo "linux clippy failed: $p [$f]"; }
  done
  echo "linux-check exit $linux"
  grep -E "^error" "$out/linux-check.log" | head -20
fi
git status --short | head
date
