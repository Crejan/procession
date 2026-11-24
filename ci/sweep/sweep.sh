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
for m in 022 002 077; do
  ( umask $m; cargo test --workspace --offline --no-fail-fast > "$out/test-$m.log" 2>&1; echo "umask $m exit $?" )
  grep -E 'FAILED|^error|panicked at' "$out/test-$m.log" | head -30
done
cargo clippy --workspace --all-targets --offline -- -D warnings > "$out/clippy.log" 2>&1
echo "clippy exit $?"
grep -E '^(error|warning)' "$out/clippy.log" | sort | uniq -c | head -20
cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order > "$out/guard.log" 2>&1
echo "guard exit $?"
grep -E 'FAILED|^error' "$out/guard.log" | head
# Clippy per feature set of p-act, p-ermit and p-usher: a workspace run unifies features and hides what shows with one set only.
sets=0
: > "$out/clippy-sets.log"
for f in "" "--no-default-features" "--features service" "--features service-http" "--features broker-tls" "--features service-broker" \
         "--features pact" "--features pact-tls" "--features toml" "--features guard-preserve-order" \
         "--features service-http,pact-tls,toml" "--features service-http,service-broker,pact-tls,toml" \
         "--features https-client" "--no-default-features --features https-client" \
         "--features broker-test-support"; do
  echo "== p-act [$f]" >> "$out/clippy-sets.log"
  cargo clippy -p p-act --offline --all-targets $f -- -D warnings >> "$out/clippy-sets.log" 2>&1 || { sets=1; echo "clippy set failed: p-act [$f]"; }
done
for f in "" "--features toml" "--features json" "--features test-support" "--features toml,json,test-support"; do
  echo "== p-ermit [$f]" >> "$out/clippy-sets.log"
  cargo clippy -p p-ermit --offline --all-targets $f -- -D warnings >> "$out/clippy-sets.log" 2>&1 || { sets=1; echo "clippy set failed: p-ermit [$f]"; }
done
for f in "--no-default-features"; do
  echo "== p-usher [$f]" >> "$out/clippy-sets.log"
  cargo clippy -p p-usher --offline --all-targets $f -- -D warnings >> "$out/clippy-sets.log" 2>&1 || { sets=1; echo "clippy set failed: p-usher [$f]"; }
done
echo "clippy-sets exit $sets"
git status --short | head
date
