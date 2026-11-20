#!/bin/sh
# Clippy for each feature set of p-act and p-ermit on its own, with warnings as errors. A workspace run unifies features and
# hides what only shows with one set (a function used only under a feature is "never used" without it).
# Run from the repository root.
set -e
for f in "" "--no-default-features" "--features service" "--features service-http" "--features https-client" "--no-default-features --features https-client" "--features broker-tls" "--features service-broker" "--features broker-test-support" "--features pact" "--features pact-tls" \
         "--features toml" "--features guard-preserve-order" "--features service-http,pact-tls,toml" \
         "--features service-http,service-broker,pact-tls,toml"; do
  echo "== p-act [$f]"
  cargo clippy -p p-act --offline --all-targets $f -- -D warnings
done
for f in "" "--features toml" "--features json" "--features test-support" "--features toml,json,test-support"; do
  echo "== p-ermit [$f]"
  cargo clippy -p p-ermit --offline --all-targets $f -- -D warnings
done
