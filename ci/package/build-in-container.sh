#!/bin/sh
# The Linux release archive of one commit and the wheel of its Python package, made in a fresh container of the ci/linux
# image: the commit cloned from a git bundle, the crates and maturin fetched, the workspace tests, the repository engine's
# tests (preserve is packaged with it, and the workspace tests build it without), then ci/package/package.sh and, on
# x86_64, ci/package/wheel.sh. Run as root; the work runs as builder.
#   sh build-in-container.sh BUNDLE OUT
# BUNDLE: a git bundle of the commit (git bundle create FILE HEAD), readable by builder. OUT: where the archive, the
# wheel and their SHA256SUMS go; made if missing and given to builder. Both absolute, of letters, digits and / . _ - only.
# Run by .github/workflows/release.yml (docker on x86_64) and by hand on the node (doc/mvp-install.md, section 4).
# The script runs itself a second time as builder, in a login shell (su - builder), with --builder before the two paths.
# ci/linux/inside/clone-bundle.sh is not called: it lies in the checkout made here, and it wants the commit up front.
#
# A red test does not stop it (the operator's decision of 2026-12-16, doc/adr/a-red-test-stops-a-step-only-where-it-protects-a-
# confirmed-durable-property.md): no test of this build is on the gate's list (ci/package/release-gate.list; the release
# path's own tests run on the Mac in step 4 of mac-dry-run.sh and at the landing). The tests run, the red ones are printed at the
# end of the log under a line that says RED, REPORTED, and the archive and the wheel are made. What is no red test still
# ends it: the clone, the fetch, a test program that does not compile (or a cargo that stops for another reason), package.sh,
# wheel.sh.
#
# Exit code: 0 the archive (and on x86_64 the wheel) is made, whatever tests were red; 1 a step failed; 2 it could not start
# (a STOP line says why).
# Everything goes to standard output, so that a log keeps cargo's lines and the tests' own in their order.
set -u
exec 2>&1

stop() { echo "STOP: $*"; exit 2; }
fail() { echo "FAIL: $*"; exit 1; }
CHECKOUT=/work/procession

# safe_path WHAT PATH: an absolute path that can stand unquoted in the command su runs.
safe_path() {
  case "$2" in /*) ;; *) stop "$1 must be an absolute path: $2" ;; esac
  case "$2" in *[!A-Za-z0-9/._-]*) stop "$1 may hold letters, digits and / . _ - only: $2" ;; esac
}

# report_red: the red tests of the two test steps, from the logs they left in $TL, under the head line that the workflow's
# summary step and the people who read the log look for. Nothing where no step was red. The failing tests are named with
# their test binary (cargo's "Running" line); at most 40 for a step.
report_red() {
  [ -s "$TL/red" ] || return 0
  echo "RED, REPORTED, and they do not stop this release (the operator's decision of 2026-12-16; no test of this build is on the gate's list):"
  while read -r step; do
    awk -v step="$step" '
      BEGIN { bin = "(before the first test binary)" }
      /^ *Running / { bin = $0; sub(/^ *Running /, "", bin); sub(/\(.*\/deps\//, "(", bin); sub(/-[0-9a-f]+\)$/, ")", bin); next }
      /^ *Doc-tests / { bin = $0; sub(/^ *Doc-tests /, "doc-tests ", bin); next }
      /^test .* \.\.\. FAILED$/ {
        name = $0; sub(/^test /, "", name); sub(/ \.\.\. FAILED$/, "", name)
        if (++n <= 40) printf "   %s: %s: %s\n", step, bin, name
      }
      END {
        if (n == 0) printf "   %s: no failing test is named (a test binary that ended without a result?)\n", step
        if (n > 40) printf "   %s: and %d more, the log has them\n", step, n - 40
      }' "$TL/$step.log"
  done < "$TL/red"
}

# settle STEP WORDS: after the test step STEP (workspace or engine), which left $TL/STEP.log and, where it was red,
# $TL/STEP.red. A red step is reported where cargo says that a test failed; a step that is red for another reason (a test
# program that does not compile, a lock file that is out of date, a crate that is missing) ends the script.
settle() {
  [ -f "$TL/$1.red" ] || return 0
  if grep -q '^error: could not compile' "$TL/$1.log" || ! grep -Eq '^error: (test|doctest) failed' "$TL/$1.log"; then
    fail "the $2 stopped for a reason that is no red test (a test program that does not compile?): no archive is made"
  fi
  echo "$1" >> "$TL/red"
  echo "the $2 were red: reported, and the archive is made; the failing tests are listed at the end of this log"
}

# -- as builder: clone, fetch, test, package ------------------------------------------------------------------------
if [ "${1:-}" = --builder ]; then
  [ "$#" = 3 ] || stop "usage: sh build-in-container.sh --builder BUNDLE OUT (run by the script itself)"
  BUNDLE=$2
  OUT=$3
  [ "$(id -u)" != 0 ] || stop "--builder runs as builder, not as root"
  command -v cargo >/dev/null 2>&1 || stop "cargo is not on the PATH of builder's login shell (/etc/profile.d/ci-rust.sh)"
  cd "$CHECKOUT" || stop "cannot enter $CHECKOUT"
  echo "== the commit, from $BUNDLE"
  git -c init.defaultBranch=build init -q . || stop "git init failed"
  git bundle verify -q "$BUNDLE" || stop "$BUNDLE is not a git bundle this checkout can take"
  git fetch -q "$BUNDLE" HEAD || stop "git fetch from $BUNDLE failed"
  git -c advice.detachedHead=false checkout -q --detach FETCH_HEAD || stop "git checkout of the bundle's HEAD failed"
  COMMIT=$(git rev-parse --verify HEAD) || stop "cannot read the commit of the clone"
  CHANGED=$(git status --porcelain) || stop "git status failed in the clone"
  [ -z "$CHANGED" ] || stop "the clone has files that differ from the commit $COMMIT: $CHANGED"
  echo "commit: $COMMIT"
  echo "== the limit of open files"
  # dash, the sh of the image, has -n and -H.
  # shellcheck disable=SC3045
  echo "open files: soft $(ulimit -n), hard $(ulimit -Hn)"
  echo "== cargo fetch --locked"
  cargo fetch --locked || fail "cargo fetch --locked failed"
  # A release has a wheel for x86_64 only. Its build tool is fetched now, so that all that needs the network is first.
  WHEEL=
  if [ "$(uname -m)" = x86_64 ]; then
    WHEEL=$CHECKOUT/target/maturin
    echo "== sh ci/package/wheel.sh --fetch $WHEEL"
    sh ci/package/wheel.sh --fetch "$WHEEL" || fail "cannot get maturin"
  fi
  # What the two test steps print is kept in a log each, beside what goes to standard output, to name the red tests at the
  # end. A red step writes its .red file (the group is a pipeline: nothing it sets reaches this shell). The text of the two
  # cargo commands is the text of ci/linux/overlay-run.sh (ci/linux/tests/run-tests.sh holds them against each other).
  TL=$(mktemp -d) || stop "cannot make a directory for the logs of the tests"
  : > "$TL/red"
  trap report_red EXIT
  # --show-output: what a passing test printed is in the log too, its SKIPPED lines included.
  {
    echo "== cargo test --workspace --locked --offline --no-fail-fast -- --show-output"
    P_ERMIT_REQUIRE_PYTHON=1 cargo test --workspace --locked --offline --no-fail-fast -- --show-output \
      || : > "$TL/workspace.red"
  } 2>&1 | tee "$TL/workspace.log"
  settle workspace "workspace tests"
  # The engine's tests, as the step reserve-engine of ci/sweep and ci/linux runs them: debug builds of the commit's sources
  # and locked crates with features no packaged build has (package.sh refuses them), not the binary that is packaged. They
  # need restic, sshd, ssh, ssh-keygen and ssh-agent, which the image has; with the two switches a test that lacks one
  # fails instead of saying SKIPPED.
  {
    echo "== cargo test -p p-reserve-core -p p-reserve --locked --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output"
    PRESERVE_TESTS_STRICT=1 PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve-core -p p-reserve --locked --offline \
      --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output \
      || : > "$TL/engine.red"
  } 2>&1 | tee "$TL/engine.log"
  settle engine "engine tests"
  echo "== sh ci/package/package.sh --offline --out $OUT"
  sh ci/package/package.sh --offline --out "$OUT" || fail "package.sh failed with exit code $?"
  if [ -n "$WHEEL" ]; then
    echo "== sh ci/package/wheel.sh --offline --maturin $WHEEL/bin/maturin --out $OUT"
    sh ci/package/wheel.sh --offline --maturin "$WHEEL/bin/maturin" --out "$OUT" || fail "wheel.sh failed with exit code $?"
  else
    echo "no wheel: a release has none for $(uname -m)"
  fi
  exit 0
fi

# -- as root: preconditions (nothing changed yet) ---------------------------------------------------------------------
[ "$#" = 2 ] || stop "usage: sh build-in-container.sh BUNDLE OUT"
BUNDLE=$1
OUT=$2
[ "$(id -u)" = 0 ] || stop "run this as root: it makes the directories of builder and then runs as builder"
for tool in su id install chown mkdir ls git; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed"
done
HERE=$(cd "$(dirname "$0")" && pwd -P) || stop "cannot find the directory of this script"
SELF=$HERE/$(basename "$0")
safe_path "this script" "$SELF"
safe_path BUNDLE "$BUNDLE"
safe_path OUT "$OUT"
id builder >/dev/null 2>&1 || stop "there is no user builder (the ci/linux image makes it)"
[ -f "$BUNDLE" ] || stop "$BUNDLE is not a file"
su builder -c "test -r $BUNDLE && test -r $SELF" || stop "builder cannot read $BUNDLE or $SELF (chmod 0644)"
if [ -e "$CHECKOUT" ]; then
  [ -d "$CHECKOUT" ] || stop "$CHECKOUT is not a directory"
  [ -z "$(ls -A "$CHECKOUT")" ] || stop "$CHECKOUT is not empty: this is not a fresh container, or a clone was made before"
fi
[ ! -e "$OUT" ] || [ -d "$OUT" ] || stop "$OUT is not a directory"

# -- the directories of builder ------------------------------------------------------------------------------------------
install -d -m 0755 /work || stop "cannot make /work"
install -d -o builder -g builder -m 0755 /work/cargo-home "$CHECKOUT" || stop "cannot make /work/cargo-home and $CHECKOUT"
mkdir -p "$OUT" || stop "cannot make $OUT"
chown builder:builder "$OUT" || stop "cannot give $OUT to builder"

su - builder -c "sh $SELF --builder $BUNDLE $OUT"
RC=$?
case "$RC" in 0|2) exit "$RC" ;; *) exit 1 ;; esac
