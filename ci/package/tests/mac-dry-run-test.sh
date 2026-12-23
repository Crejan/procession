#!/bin/sh
# Tests of mac-dry-run.sh's flow, with build-mac.sh --compile-only and --dry-run under it, on any machine with git:
#   sh ci/package/tests/mac-dry-run-test.sh
# What it protects, each check named by its property:
#   a_fault_a_macs_compiler_shows_stops_the_run_before_any_tag
#   a_red_test_of_the_gates_list_stops_before_anything_is_pushed
#   a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on
#   the_tag_name_is_the_one_baked_into_the_dry_runs_mac_archive
# (the gate's list is ci/package/release-gate.list, the real one: the stand-in sweep names two steps, `test` and
# `release-script-test`). WHAT THIS DOES NOT TEST: anything a Mac or the runner does. cargo, rustc, package.sh, wheel.sh,
# xcodebuild, swift, uname, id, date, sleep and mktemp are stand-ins (package.sh and wheel.sh are fake-mac-tools.sh, which
# makes an archive and a wheel of the shape build-mac.sh checks, but with no byte of the real ones), and the candidate's
# ci/sweep/sweep.sh is one with two steps: that the real sweep's steps run and pass on a Mac is not seen here. GitHub is a bare
# repository that git reads through a url rewrite, so the tags it has are git's own. mac-dry-run.sh and build-mac.sh run as
# copies in which the one line that fixes the PATH puts the stand-ins first. It writes only under a directory of its own in
# $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
unset CLAUDECODE CDPATH GITHUB_SHA GITHUB_REPOSITORY GITHUB_STEP_SUMMARY
# Not the account's git settings: a signing of commits or tags there would stop the test's own.
GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_GLOBAL
HERE=$(cd "$(dirname "$0")" && pwd -P)
ROOT=$(cd "$HERE/../../.." && pwd -P)
. "$HERE/../../hand-test/tests/time-limit.sh" || exit 2
T=$(mktemp -d "${TMPDIR:-/tmp}/mac-dry-run-test.XXXXXX") || { echo "STOP: cannot make a directory"; exit 2; }
T=$(cd "$T" && pwd -P)
trap 'rm -rf "${T:?}"' EXIT
FAILED=0
ok() { echo "PASS: $*"; }
bad() { FAILED=1; echo "FAIL: $*"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
has() { if grep -qF -- "$2" "$T/out"; then ok "$1"; else bad "$1: '$2' is not in what it printed"; sed 's/^/    | /' "$T/out"; fi; }
hasnot() { if grep -qF -- "$2" "$T/out"; then bad "$1: '$2' is in what it printed"; else ok "$1"; fi; }

# -- the stand-ins ----------------------------------------------------------------------------------------------------------
BIN=$T/bin
mkdir "$BIN" "$T/tools" || exit 2
fake() { cat > "$BIN/$1" && chmod 0755 "$BIN/$1" || exit 2; }
fake uname <<'FAKE'
#!/bin/sh
case "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) echo Darwin ;; esac
FAKE
fake id <<'FAKE'
#!/bin/sh
echo 501
FAKE
fake date <<'FAKE'
#!/bin/sh
[ "$*" = +%Y-%m-%d ] && { echo 2026-12-08; exit 0; }
exec /bin/date "$@"
FAKE
fake sleep <<'FAKE'
#!/bin/sh
exit 0
FAKE
# The temporary directories that build-mac.sh and mac-dry-run.sh make under /tmp lie under the test's own.
fake mktemp <<'FAKE'
#!/bin/sh
case "$*" in
  "-d /tmp/pb.XXXXXX") exec /usr/bin/mktemp -d "$FAKE_TMP/pb.XXXXXX" ;;
  "-d /tmp/rt.XXXXXX") exec /usr/bin/mktemp -d "$FAKE_TMP/rt.XXXXXX" ;;
esac
exec /usr/bin/mktemp "$@"
FAKE
fake security <<'FAKE'
#!/bin/sh
exit 1
FAKE
fake xcodebuild <<'FAKE'
#!/bin/sh
echo "Xcode 99.0"
FAKE
fake swift <<'FAKE'
#!/bin/sh
echo "Swift version 99.0"
FAKE
fake rustc <<'FAKE'
#!/bin/sh
echo "rustc 1.97.0 (stand-in)"
FAKE
fake cargo <<'FAKE'
#!/bin/sh
echo "cargo $*" >> "$STATE/events"
case "$1 ${FAIL_COMPILE:-}" in
  "test test")
    echo "error[E0425]: cannot find value \`nothing\` in this scope"
    echo "  --> crates/p-reserve/src/mac_only.rs:41:9"
    exit 101 ;;
esac
exit 0
FAKE
cp "$HERE/fake-mac-tools.sh" "$T/tools/package.sh" && cp "$HERE/fake-mac-tools.sh" "$T/tools/wheel.sh" || exit 2

# -- the checkout and GitHub ------------------------------------------------------------------------------------------------
TODAY=release-2026-12-08
# world: a new checkout, GitHub and home: the checkout at NEW (the candidate), GitHub with main at OLD and no tag.
world() {
  W=$T/w
  rm -rf "${W:?}"
  CO=$W/checkout STATE=$W/state GITHUB_DIR=$W/github.git OUT=$W/out
  mkdir -p "$CO/ci/package" "$CO/ci/linux" "$CO/crates/p-ledge/mac/hand-test" "$CO/ci/sweep" "$STATE" "$W/home/procession-archives" "$W/tmp" || exit 2
  for f in mac-dry-run.sh build-mac.sh; do
    sed 's|^PATH=/usr/bin:/bin:/usr/sbin:/sbin$|PATH=$FAKE_BIN:/usr/bin:/bin:/usr/sbin:/sbin|' "$ROOT/ci/package/$f" > "$CO/ci/package/$f"
    grep -q '^PATH=\$FAKE_BIN:' "$CO/ci/package/$f" || { echo "STOP: $f has no line that fixes its PATH"; exit 2; }
  done
  cp "$ROOT/ci/package/release-gate.list" "$ROOT/ci/package/mac-values.sh" "$CO/ci/package/" || exit 2
  cp "$ROOT/crates/p-ledge/mac/hand-test/found.sh" "$CO/crates/p-ledge/mac/hand-test/" || exit 2
  echo 'RUST=1.97.0' > "$CO/ci/linux/run.sh"
  # package.sh and wheel.sh of the commit: the stand-ins, which fail with a compiler's message where asked to.
  cat > "$CO/ci/package/package.sh" <<'FAKE'
#!/bin/sh
if [ "${FAIL_COMPILE:-}" = package ]; then
  echo "== swift build -c release --product preserve-app (mac/apps of the commit, in a copy)"
  echo "mac/apps/Sources/PreserveApp/Window.swift:12:7: error: cannot find 'nothing' in scope" >&2
  echo "FAIL: preserve's app: swift build ended with 1" >&2
  exit 1
fi
echo "package.sh $*" >> "$FAKE_STATE/events"
FAKE_BUILT_COMMIT=$(cat .git/HEAD) exec sh "$FAKE_TOOLS/package.sh" "$@"
FAKE
  cat > "$CO/ci/package/wheel.sh" <<'FAKE'
#!/bin/sh
FAKE_BUILT_COMMIT=$(cat .git/HEAD) exec sh "$FAKE_TOOLS/wheel.sh" "$@"
FAKE
  # FAIL_TEST names a sweep step that is red.
  cat > "$CO/ci/sweep/sweep.sh" <<'FAKE'
#!/bin/sh
[ "$1" != --test-steps ] || { echo test; echo release-script-test; exit 0; }
echo "mac-test $2 $(git rev-parse HEAD)" >> "$STATE/events"
mkdir -p "$TMPDIR/sweep"
if [ "${FAIL_TEST:-}" = "$2" ]; then
  echo 'test the_mac_part::holds ... FAILED' > "$TMPDIR/sweep/$2.log"
  echo "$2 exit 101"
  exit 1
fi
[ "$2" != release-script-test ] || echo "reserve-engine SKIPPED: restic is not on the PATH"
echo "$2 exit 0"
FAKE
  printf 'the profile\n' > "$W/home/profile"
  git init -q --bare "$GITHUB_DIR" && git init -q "$CO" && git -C "$CO" symbolic-ref HEAD refs/heads/main || exit 2
  git -C "$CO" config user.name test && git -C "$CO" config user.email test@example.invalid || exit 2
  git -C "$CO" add -A && git -C "$CO" commit -qm old || exit 2
  OLD=$(git -C "$CO" rev-parse HEAD)
  git -C "$CO" push -q "$GITHUB_DIR" main || exit 2
  echo more > "$CO/more" && git -C "$CO" add more && git -C "$CO" commit -qm new || exit 2
  NEW=$(git -C "$CO" rev-parse HEAD)
  SHORT=$(echo "$NEW" | cut -c 1-12)
}
# run [NAME=VALUE...]: mac-dry-run.sh in the world, with its output directory $OUT; sets RC; what it printed is in $T/out.
run() {
  : > "$STATE/events"
  rm -rf "${OUT:?}"
  ( cd "$CO" && ulimit -t 300 && ulimit -f 200000 && env HOME="$W/home" PATH="$BIN:$PATH" FAKE_BIN="$BIN" FAKE_TMP="$W/tmp" STATE="$STATE" \
    FAKE_STATE="$STATE" FAKE_TOOLS="$T/tools" GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="url.$GITHUB_DIR.insteadOf" \
    GIT_CONFIG_VALUE_0=https://github.com/example/things GIT_CONFIG_NOSYSTEM=1 "$@" \
    sh ci/package/mac-dry-run.sh --out "$OUT" --repo example/things --team TEAM123456 --holder-profile "$W/home/profile" ) > "$T/out" 2>&1 < /dev/null
  RC=$?
}
there_tags() { git -C "$GITHUB_DIR" tag --list | tr '\n' ' '; }
built() { grep -c '^package.sh' "$STATE/events"; }
# a_tag_of NAME COMMIT: GitHub has the tag NAME on COMMIT.
a_tag_of() { git -C "$CO" tag "$1" "$2" && git -C "$CO" push -q "$GITHUB_DIR" "refs/tags/$1" && git -C "$CO" tag -d "$1" > /dev/null || exit 2; }

# -- the tag name is the one baked into the Mac archive -------------------------------------------------------------------------
P=the_tag_name_is_the_one_baked_into_the_dry_runs_mac_archive
world
summary=$W/summary.md
run GITHUB_STEP_SUMMARY="$summary"
same "the run is green" "$RC" 0
same "$P: the artifact holds the archive, the wheel, SHA256SUMS and the record of the tests, and nothing else" \
  "$(ls "$OUT" | tr '\n' ' ')" "SHA256SUMS mac-tests.txt p_ermit-0.1.0+g$SHORT-cp312-abi3-macosx_11_0_arm64.whl procession-$SHORT-arm64-darwin.tar.gz "
same "$P: SHA256SUMS has the two lines and they hold" "$(awk 'END { print NR }' "$OUT/SHA256SUMS") $(cd "$OUT" && shasum -a 256 -c SHA256SUMS > /dev/null 2>&1 && echo ok)" "2 ok"
same "$P: the archive's BUILD-INFO says the name that was baked in" \
  "$(tar -xOzf "$OUT/procession-$SHORT-arm64-darwin.tar.gz" "procession-$SHORT-arm64-darwin/BUILD-INFO" | grep -c "^release: $TODAY\$")" 1
same "$P: and so does the commit" \
  "$(tar -xOzf "$OUT/procession-$SHORT-arm64-darwin.tar.gz" "procession-$SHORT-arm64-darwin/BUILD-INFO" | grep -c "^commit: $NEW\$")" 1
same "$P: package.sh was given that name" "$(grep '^package.sh' "$STATE/events" | grep -c -e "--release $TODAY ")" "$(built)"
has "$P: the Mac's pledge says that name" "pledge 0.0.0 (release $TODAY, built from $SHORT)"
has "the digests are printed for the promotion to compare" "procession-sha256sums: $(sed -n 1p "$OUT/SHA256SUMS")"
same "they are in the summary too" "$(grep -c "^$(sed -n 2p "$OUT/SHA256SUMS")\$" "$summary")" 1
same "the compile came first, then the tests, then the archive" \
  "$(grep -e '^cargo test' -e '^mac-test' -e '^package.sh' "$STATE/events" | sed -e "s/^\(mac-test .*\) $NEW\$/\1/" -e 's/^package.sh .*/package.sh/' | tr '\n' ';')" \
  "cargo test --workspace --locked --offline --no-run;package.sh;mac-test test;mac-test release-script-test;package.sh;"
same "a failed run leaves an artifact no one may use: this one is the whole" "$(ls -d "$W/tmp"/rt.* 2> /dev/null | grep -c .)" 0
# The name is the next free one where another commit has today's, and the tag's where this commit has one.
world
a_tag_of "$TODAY" "$OLD"
run
has "$P: today's name is another commit's: the next free one" "the release's name: $TODAY-2 (GitHub has no tag of it)"
same "$P: and the archive carries it" "$(tar -xOzf "$OUT/procession-$SHORT-arm64-darwin.tar.gz" "procession-$SHORT-arm64-darwin/BUILD-INFO" | grep -c "^release: $TODAY-2\$")" 1
world
a_tag_of release-2026-11-30 "$NEW"
run
has "$P: a tag GitHub has on this very commit is its name" "the release's name: release-2026-11-30, the tag GitHub has on this commit already"
same "$P: and the archive carries it" "$(tar -xOzf "$OUT/procession-$SHORT-arm64-darwin.tar.gz" "procession-$SHORT-arm64-darwin/BUILD-INFO" | grep -c '^release: release-2026-11-30$')" 1
same "the dry run pushes and tags nothing" "$(there_tags)" "release-2026-11-30 "

# -- a fault the compiler shows -------------------------------------------------------------------------------------------------
P=a_fault_a_macs_compiler_shows_stops_the_run_before_any_tag
for fault in package test; do
  world
  run FAIL_COMPILE=$fault
  same "$P: $fault: the run stops" "$RC" 1
  same "$P: $fault: no artifact is left" "$(ls -A "$OUT" | grep -c .)" 0
  same "$P: $fault: no test runs and nothing is built" "$(grep -c '^mac-test' "$STATE/events") $(grep -c '^package.sh' "$STATE/events")" "0 0"
  case $fault in
    package)
      has "$P: it names what failed" "what failed: package.sh: == swift build -c release --product preserve-app"
      has "$P: the compiler's error with file and line" "| mac/apps/Sources/PreserveApp/Window.swift:12:7: error:" ;;
    test)
      has "$P: it names what failed" "what failed: the test programs of the workspace"
      has "$P: the compiler's error with file and line" "|   --> crates/p-reserve/src/mac_only.rs:41:9" ;;
  esac
done

# -- the Mac's tests ----------------------------------------------------------------------------------------------------------
P=a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on
world
run FAIL_TEST=test GITHUB_STEP_SUMMARY="$W/summary.md"
same "$P: the run goes on to the archive and ends green" "$RC $(ls "$OUT" | grep -c .)" "0 4"
same "$P: every step runs" "$(grep '^mac-test' "$STATE/events" | tr '\n' ';')" "mac-test test $NEW;mac-test release-script-test $NEW;"
same "$P: the record names the red test" "$(sed -n 's/^red, reported: \(test: the_mac_part::holds\), log .*/\1/p' "$OUT/mac-tests.txt")" "test: the_mac_part::holds"
has "$P: the head line says it does not stop the release" "RED, REPORTED, and they do not stop this release"
same "$P: the summary has it" "$(grep -c 'test: the_mac_part::holds' "$W/summary.md")" 1
same "a step that did not run is in the record, not hidden" "$(grep -c '^not run: reserve-engine SKIPPED: restic is not on the PATH$' "$OUT/mac-tests.txt")" 1

P=a_red_test_of_the_gates_list_stops_before_anything_is_pushed
world
run FAIL_TEST=release-script-test
same "$P: the run stops" "$RC" 1
has "$P: the STOP names the failing test" "STOP: the tests of this Mac are red where the gate's list names them: release-script-test: the_mac_part::holds, log "
same "$P: every step runs" "$(grep '^mac-test' "$STATE/events" | tr '\n' ';')" "mac-test test $NEW;mac-test release-script-test $NEW;"
same "$P: no archive is built and no file is left for the promotion" "$(grep -c '^package.sh' "$STATE/events") $(ls -A "$OUT" | grep -c .)" "1 0"
same "$P: and nothing is on GitHub" "$(there_tags)$(git -C "$GITHUB_DIR" rev-parse refs/heads/main)" "$OLD"
same "the tests' clone and temporary directory are gone" "$(ls -d "$W/tmp"/rt.* "$W/home/procession-archives/$TODAY/mac-test" 2> /dev/null | grep -c .)" 0

# -- what it refuses ----------------------------------------------------------------------------------------------------------
world
echo changed >> "$CO/more"
run
same "a changed file stops the run" "$RC" 1
has "and is named" "|  M more"
world
mkdir "$OUT" && echo x > "$OUT/x"
( cd "$CO" && env HOME="$W/home" PATH="$BIN:$PATH" FAKE_BIN="$BIN" sh ci/package/mac-dry-run.sh --out "$OUT" --repo example/things ) > "$T/out" 2>&1 < /dev/null
same "an output directory that is not empty is refused" "$?" 2

[ "$FAILED" = 0 ] && echo "all mac-dry-run.sh tests passed"
exit "$FAILED"
