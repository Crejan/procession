#!/bin/sh
# Clippy for each feature set of ci/clippy-sets.txt on its own, with warnings as errors. A workspace run unifies features and
# hides what only shows with one set (a function used only under a feature is "never used" without it).
# Run from the repository root. Stops at the first set that fails.
set -e
SETS=ci/clippy-sets.txt
[ -f "$SETS" ] || { echo "no $SETS: run from the repository root"; exit 2; }
while IFS='|' read -r crate flags; do
  case "$crate" in ''|'#'*) continue ;; esac
  echo "== $crate [$flags]"
  cargo clippy -p "$crate" --offline --all-targets $flags -- -D warnings < /dev/null
done < "$SETS"
