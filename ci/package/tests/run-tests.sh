#!/bin/sh
# Tests of build-mac.sh's and sign-mac.sh's own flow, on a Mac, against stand-ins for Apple's tools, gh, cargo, rustc, mktemp,
# package.sh and wheel.sh (fake-mac-tools.sh):
#   sh ci/package/tests/run-tests.sh
# What each refuses, in which order it calls what, with which arguments, what it prints, and that nothing is published after a
# STOP. WHAT THIS DOES NOT TEST: anything of Apple, GitHub, cargo or the real package.sh. The stand-ins do not model them: that
# xcodebuild, codesign, pkgbuild, the notary, the stapler, Gatekeeper, gh or cargo take these arguments and answer like this,
# and that the workspace builds and packs on a Mac, is shown by the operator's first run only.
# Each script runs as a copy in which the one line that fixes its PATH puts the stand-ins first, so that none of the real
# tools is reached. git, shasum, plutil, tar, awk, sed and the like are the real ones. build-mac.sh's copy lies in a
# repository made here, which it clones: its package.sh and wheel.sh are the stand-in.
# It writes only under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
SIGN=$HERE/../sign-mac.sh
BUILD=$HERE/../build-mac.sh
[ "$(uname -s)" = Darwin ] || { echo "STOP: these tests run on a Mac (shasum, plutil, stat and cp as macOS has them)"; exit 2; }

T=$(mktemp -d "${TMPDIR:-/tmp}/sign-mac-tests.XXXXXX") || { echo "STOP: cannot make a directory under ${TMPDIR:-/tmp}"; exit 2; }
trap 'rm -rf "${T:?}"' EXIT
FAILED=0
COUNT=0
ok() { COUNT=$((COUNT + 1)); echo "PASS: $*"; }
bad() { COUNT=$((COUNT + 1)); FAILED=1; echo "FAIL: $*"; }
check() { what=$1; shift; if "$@" > "$T/last.out" 2>&1; then ok "$what"; else bad "$what"; sed 's/^/    | /' "$T/last.out"; fi; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }
has() { if grep -qF -- "$3" "$2" 2> /dev/null; then ok "$1"; else bad "$1: '$3' is not in it"; sed 's/^/    | /' "$2"; fi; }
hasnot() { if grep -qF -- "$3" "$2" 2> /dev/null; then bad "$1: '$3' is in it"; else ok "$1"; fi; }
# names DIR: what lies in DIR, in the order of the bytes, on one line.
names() { ( cd "$1" && find . -mindepth 1 -maxdepth 1 | sed 's|^\./||' | LC_ALL=C sort | tr '\n' ' ' ); }

echo "== syntax"
for f in "$SIGN" "$BUILD" "$HERE/run-tests.sh" "$HERE/fake-mac-tools.sh"; do check "sh -n ${f##*/}" sh -n "$f"; done

TAG=release-2026-11-30
MAC=mac-$TAG
UNSIGNED=mac-unsigned-$TAG
OTHER=ffffffffffffffffffffffffffffffffffffffff
REPO=example/things
TEAM=TEAM123456
APP="Developer ID Application: Example Works ($TEAM)"
INST="Developer ID Installer: Example Works ($TEAM)"
APP_HASH=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
PROFILE="my notary profile"

BIN=$T/bin
mkdir "$BIN"
for tool in gh security codesign pkgbuild productsign pkgutil xcrun spctl curl xcodebuild xcode-select cargo rustc mktemp package.sh wheel.sh; do
  cp "$HERE/fake-mac-tools.sh" "$BIN/$tool"; chmod 0755 "$BIN/$tool"
done
SYSTEM=/usr/bin:/bin:/usr/sbin:/sbin
COPY=$T/sign-mac.sh
sed "s|^PATH=$SYSTEM\$|PATH=$BIN:$SYSTEM|" "$SIGN" > "$COPY"
same "sign-mac.sh: the tools come from the system's directories only, and the copy differs in that one line" "$(diff "$SIGN" "$COPY" | grep -c '^>')" 1
# The checkout build-mac.sh lies in: the tag on its first commit, a later commit checked out, a file that is in no commit.
CHECKOUT=$T/checkout
MAKE=$CHECKOUT/ci/package/build-mac.sh
mkdir -p "$CHECKOUT/ci/package" "$CHECKOUT/ci/linux"
sed "s|^PATH=$SYSTEM\$|PATH=$BIN:$SYSTEM|" "$BUILD" > "$MAKE"
same "build-mac.sh: the same, and cargo's directory comes after them" "$(diff "$BUILD" "$MAKE" | grep -c '^>') $(grep -c "^BUILD_PATH=[$]PATH:" "$BUILD")" "1 1"
cp "$HERE/fake-mac-tools.sh" "$CHECKOUT/ci/package/package.sh"
cp "$HERE/fake-mac-tools.sh" "$CHECKOUT/ci/package/wheel.sh"
echo "RUST=1.97.0" > "$CHECKOUT/ci/linux/run.sh"
g() { git -C "$CHECKOUT" -c user.name=t -c user.email=t@example.org -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
if ! { g -c init.defaultBranch=agent/test init -q . && g add ci && g commit -q -m "the release" && g tag "$TAG" \
  && echo later > "$CHECKOUT/later" && g add later && g commit -q -m later && echo untracked > "$CHECKOUT/untracked"; }; then
  echo "STOP: cannot make the test's repository with its tag: nothing more is run"; exit 2
fi
COMMIT=$(git -C "$CHECKOUT" rev-parse --verify "refs/tags/$TAG^{commit}")
SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
# The first 12 characters of the commit, and another commit.
ALMOST=$SHORT$(printf '%s\n' "$OTHER" | cut -c 13-40)
NAME=procession-$SHORT-arm64-darwin
LINUX=procession-$SHORT-x86_64-linux.tar.gz
LINUX_WHEEL=p_ermit-0.1.0+g$SHORT-cp312-abi3-manylinux_2_41_x86_64.whl
WHEEL=p_ermit-0.1.0+g$SHORT-cp312-abi3-macosx_11_0_arm64.whl
# What the build is given as Xcode's directory: the environment's, else the one under /Applications if it is there.
XCODE=${DEVELOPER_DIR:-}
if [ -z "$XCODE" ] && [ -d /Applications/Xcode.app/Contents/Developer ]; then XCODE=/Applications/Xcode.app/Contents/Developer; fi
# Without those lines a copy would reach the real tools: nothing further is run.
[ "$FAILED" = 0 ] || { echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; }

# built DIR [VARIABLE=VALUE...]: what build-mac.sh leaves in its out, made by the stand-in for package.sh.
mkdir "$T/scratch"
built() {
  dir=$1; shift
  rm -rf "$dir"; mkdir -p "$dir"
  env FAKE_STATE="$T/scratch" FAKE_BUILT_COMMIT="$COMMIT" "$@" sh "$BIN/package.sh" --release "$TAG" --out "$dir" > /dev/null < /dev/null \
    || { echo "STOP: the stand-in for package.sh failed: nothing more is run"; exit 2; }
}
built "$T/built"
# A state in which every step can pass: the tag, one that begins with its name, and the release with the Linux archive and
# wheel.
S=$T/state
mkdir "$S" "$S/repo" "$S/repo/releases" "$S/repo/releases/$TAG" "$S/repo/releases/$TAG/assets"
echo false > "$S/repo/releases/$TAG/draft"
echo "a Linux archive" > "$S/repo/releases/$TAG/assets/$LINUX"
echo "a Linux wheel" > "$S/repo/releases/$TAG/assets/$LINUX_WHEEL"
( cd "$S/repo/releases/$TAG/assets" && shasum -a 256 "$LINUX_WHEEL" "$LINUX" > SHA256SUMS )
printf '%s commit %s\n%s-2 commit %s\n' "$TAG" "$COMMIT" "$TAG" "$OTHER" > "$S/repo/tags"
: > "$S/repo/objects"
# The team's is neither the first nor the last; another team's has the same beginning.
cat > "$S/identities-codesigning" <<LIST
  1) BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB "Apple Development: someone@example.org (OTHER12345)"
  2) $APP_HASH "$APP"
  3) CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC "Developer ID Application: Example Works (OTHER12345)"
     3 valid identities found
LIST
sed '/identities found/d' "$S/identities-codesigning" > "$S/identities"
printf '  4) %s "%s"\n     4 valid identities found\n' DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD "$INST" >> "$S/identities"

# fresh: a copy of it and a home, for the runs that follow. signable: and in that home the archive build-mac.sh leaves.
N=0
fresh() {
  N=$((N + 1)); S=$T/$N/state; H=$T/$N/home
  mkdir "$T/$N" "$H"
  cp -R "$T/state" "$S"
  M=$H/procession-archives/$TAG/mac-build
  B=$M/out
  W=$H/procession-archives/$TAG/mac
  PKG=$W/release/procession-$TAG-arm64.pkg
}
signable() { fresh; mkdir -p "$M"; cp -R "$T/built" "$B"; }
# run [VARIABLE=VALUE...] COMMAND...: one run; its output in SCREEN, its exit code in RC, a typed line on its standard input.
# The kernel ends a run that loops: no file over 1 MiB (macOS's /bin/sh counts -f in KiB), no process over 10 s of CPU. Such a
# run is a failed case.
echo "typed at the terminal" > "$T/typed"
run() {
  SCREEN=$T/$N/screen
  # shellcheck disable=SC3045 # -t is not POSIX; the /bin/sh of macOS, where this runs, has it.
  ( ulimit -f 1024 && ulimit -t 10 || exit 99; exec env PATH="$BIN:$SYSTEM" HOME="$H" FAKE_STATE="$S" "$@" ) > "$SCREEN" 2>&1 < "$T/typed"
  RC=$?
  case "$RC" in
    99) echo "STOP: the limits of a run cannot be set: nothing more is run"; exit 2 ;;
    152|153) bad "the script did not end: the kernel stopped it at its limit of CPU or of file size (exit code $RC), in case $N" ;;
  esac
}
# sign: a run of sign-mac.sh with every option but --publish. publish [VARIABLE=VALUE...]: with it.
sign() { run sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE"; }
publish() { run "$@" sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE" --publish; }
# make: a run of build-mac.sh without --publish. make_public [VARIABLE=VALUE...]: with it.
make() { run sh "$MAKE" "$TAG" --repo "$REPO"; }
make_public() { run "$@" sh "$MAKE" "$TAG" --repo "$REPO" --publish; }
# The calls by their names, one per line.
order() {
  sed -E -n -e 's/^(gh|xcrun) \[([^]]*)\] \[([^]]*)\].*/\1 \2 \3/p' -e 's/^(codesign|xcodebuild|rustc|cargo) \[([^]]*)\].*/\1 \2/p' \
    -e 's/^(pkgbuild|pkgutil|spctl|security|productsign|curl|xcode-select|package\.sh|wheel\.sh)( .*)?$/\1/p' -e '/^pledge /p' "$S/calls" \
    | grep -Ev '^xcrun --find|^gh api'
}
unpublished() { if grep -qE '^gh \[release\] \[(create|edit|upload|delete)' "$S/calls" 2> /dev/null; then bad "$1: $(grep '^gh .release' "$S/calls" | tr '\n' ' ')"; else ok "$1"; fi; }
unsigned() { if grep -qE '^(codesign|pkgbuild|productsign) ' "$S/calls" 2> /dev/null; then bad "$1: $(grep -E '^(codesign|pkgbuild)' "$S/calls" | head -n 1)"; else ok "$1"; fi; }
unbuilt() { if grep -qE '^(xcodebuild|rustc|cargo|package\.sh|wheel\.sh) ' "$S/calls" 2> /dev/null; then bad "$1: $(grep -E '^(xcodebuild|rustc|cargo|package|wheel)' "$S/calls" | head -n 1)"; else ok "$1"; fi; }
# stopped WHAT WORDS: exit code 1, a STOP line with the words, a NOT DONE line that says nothing was published, and nothing was.
stopped() {
  if [ "$RC" = 1 ] && grep "^STOP: " "$SCREEN" | grep -qF -- "$2" && grep -q "^NOT DONE: .*nothing was .*published" "$SCREEN"; then ok "$1"
  else bad "$1: exit code $RC, no STOP with '$2' or no NOT DONE"; sed 's/^/    | /' "$SCREEN"; fi
  unpublished "$1: nothing is published"
}
# refused WHAT WORDS: exit code 2, a STOP line with the words, and nothing was called but the search for the tools.
refused() {
  if [ "$RC" = 2 ] && grep "^STOP: " "$SCREEN" | grep -qF -- "$2"; then ok "$1"
  else bad "$1: exit code $RC, no STOP with '$2'"; sed 's/^/    | /' "$SCREEN"; fi
  same "$1: nothing is called" "$(grep -cv '^xcrun \[--find\]' "$S/calls" 2> /dev/null | grep -v '^0$')" ""
}
# tmp_gone WHAT: build-mac.sh made its temporary directory, and it is there no more.
tmp_gone() { if [ -s "$S/tmp" ] && [ ! -e "$(cat "$S/tmp")" ]; then ok "$1"; else bad "$1: $(cat "$S/tmp" 2> /dev/null) was not made or is still there"; fi; }
# no_work_dir WHAT: nothing lies where build-mac.sh has its work directory, so the next start is not refused.
no_work_dir() { same "$1" "$(names "$H/procession-archives/$TAG")" ""; }

# -- build-mac.sh ----------------------------------------------------------------------------------------------------------
echo "== build-mac.sh: a run without --publish"
fresh; make
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
UNTIL_PLEDGE="gh release view
gh release download
xcodebuild -version
rustc --version
cargo fetch
cargo test
package.sh
wheel.sh
wheel.sh
pledge --version"
same "the order of the calls: the release, Xcode, the tests, then package.sh and wheel.sh" "$(order)" "$UNTIL_PLEDGE"
unpublished "without --publish nothing is published"
has "the tests are the workspace's, locked and offline" "$S/calls" "cargo [test] [--workspace] [--locked] [--offline] [--no-fail-fast]"
hasnot "without --skip-test no test is left out" "$S/calls" "[--skip]"
hasnot "and nothing says that one was" "$SCREEN" "left out"
has "package.sh is given the tag and the out directory" "$S/calls" "package.sh [--offline] [--release] [$TAG] [--out] [$M/out]"
GIVEN="pwd=$M/src target=$M/src/target developer=$XCODE locale=${LC_ALL-unset} tmp=700 stdin=0"
same "the build runs in the clone, builds there, with Xcode's directory, the locale of the start, the run's own TMPDIR (0700), no standard input" \
  "$(tr '\n' ';' < "$S/env")" "xcodebuild developer=$XCODE;cargo fetch $GIVEN;cargo test $GIVEN;package.sh $GIVEN;wheel.sh $GIVEN;wheel.sh $GIVEN;"
has "wheel.sh fetches maturin into the clone's target" "$S/calls" "wheel.sh [--fetch] [$M/src/target/maturin]"
has "and builds with it, offline, into a directory of its own" "$S/calls" \
  "wheel.sh [--offline] [--maturin] [$M/src/target/maturin/bin/maturin] [--out] [$M/wheel]"
has "the temporary directory is asked for under /tmp, with a short name" "$S/calls" "mktemp [-d] [/tmp/pb.XXXXXX]"
tmp_gone "and it is removed at the end"
same "the clone is at the tag's commit, not at the checkout's" "$(git -C "$M/src" rev-parse HEAD)" "$COMMIT"
same "and holds nothing of the checkout that is not in that commit" "$(names "$M/src")" ".git ci "
same "nothing is written in the checkout" "$(git -C "$CHECKOUT" status --porcelain | tr '\n' ' ')" "?? untracked "
DIGEST=$(shasum -a 256 < "$M/out/$NAME.tar.gz" | cut -d ' ' -f 1)
has "the archive's path is printed" "$SCREEN" "   $M/out/$NAME.tar.gz"
has "the digest printed is the archive's" "$SCREEN" "   sha256:$DIGEST"
has "the wheel and its digest are printed" "$SCREEN" "   the wheel: $M/wheel/$WHEEL"
has "the line for a site that pins the unsigned archive" "$SCREEN" "   \"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$DIGEST\"}"
has "what the built pledge says is printed" "$SCREEN" "   pledge 0.0.0 (release $TAG, built from $SHORT)"
has "it says that this digest is not the one to pin" "$SCREEN" "pin that one"
same "out holds the archive and its SHA256SUMS, and nothing else" "$(names "$M/out")" "SHA256SUMS $NAME.tar.gz "
same "nothing is written outside the work directory" "$(cd "$H" && find . -mindepth 1 -maxdepth 3 | LC_ALL=C sort | tr '\n' ' ')" \
  "./procession-archives ./procession-archives/$TAG ./procession-archives/$TAG/mac-build "
same "the work directory is the account's only" "$(stat -f %Lp "$M")" 700
hasnot "xcode-select is never run" "$S/calls" "xcode-select"
make
same "a second run does not start: the directory is the first one's" "$RC $(shasum -a 256 < "$M/out/$NAME.tar.gz" | cut -d ' ' -f 1)" "2 $DIGEST"

echo "== build-mac.sh: a run with --publish, and sign-mac.sh after it"
fresh; make_public
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
same "the order: the build, the draft, the fetch back, the publishing" "$(order)" "$UNTIL_PLEDGE
gh release create
gh release download
gh release edit
gh release view"
has "the draft is mac-unsigned-TAG, of the tag's commit, with the archive, the wheel and SHA256SUMS" "$S/calls" \
  "gh [release] [create] [$UNSIGNED] [$NAME.tar.gz] [$WHEEL] [SHA256SUMS] [--repo] [$REPO] [--draft] [--target] [$COMMIT] [--title] [$UNSIGNED]"
DIGEST=$(shasum -a 256 < "$S/repo/releases/$UNSIGNED/assets/$NAME.tar.gz" | cut -d ' ' -f 1)
has "the digest printed is the published archive's" "$SCREEN" "   sha256:$DIGEST"
WHEEL_DIGEST=$(shasum -a 256 < "$S/repo/releases/$UNSIGNED/assets/$WHEEL" | cut -d ' ' -f 1)
same "SHA256SUMS is of the wheel and the archive" "$(tr '\n' ';' < "$S/repo/releases/$UNSIGNED/assets/SHA256SUMS")" \
  "$WHEEL_DIGEST  $WHEEL;$DIGEST  $NAME.tar.gz;"
same "its address is the last line" "$(tail -n 1 "$SCREEN")" "   https://github.example/releases/tag/$UNSIGNED"
publish
same "sign-mac.sh takes that archive, and its mac-TAG stands beside mac-unsigned-TAG" "$RC $(names "$S/repo/releases")" \
  "0 $MAC $UNSIGNED $TAG "
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"

echo "== build-mac.sh: what does not start"
start() { run sh "$MAKE" "$@"; }
fresh; start v1 --repo "$REPO"; refused "the tag 'v1'" "TAG"
fresh; start "$TAG"; refused "no --repo" "--repo"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM"; refused "an option it does not have" "does not have"
fresh; mkdir -p "$M"; echo old > "$M/old"; make
refused "a work directory that is not empty" "is not empty"
same "what lies in it is untouched" "$(ls "$M")" old
for t in a-b 'a b' 'a*' ''; do
  fresh; start "$TAG" --repo "$REPO" --skip-test "$t"; refused "--skip-test '$t'" "--skip-test takes the full name"
done
fresh; start "$TAG" --repo "$REPO" --skip-test; refused "--skip-test without a name" "--skip-test needs"

echo "== build-mac.sh: --skip-test"
fresh; start "$TAG" --repo "$REPO" --skip-test a_test --skip-test of::a_module::tests::one
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
SAID="left out by --skip-test: a_test;left out by --skip-test: of::a_module::tests::one;"
has "each name is handed to the test programs as a skip of the whole name" "$S/calls" \
  "cargo [test] [--workspace] [--locked] [--offline] [--no-fail-fast] [--] [--exact] [--skip] [a_test] [--skip] [of::a_module::tests::one]"
same "it is said at the test step" "$(sed -n '/^== 5\./,/^== 6\./p' "$SCREEN" | grep '^left out' | tr '\n' ';')" "$SAID"
same "and again before the last line" "$(tail -n 3 "$SCREEN" | sed '$d' | tr '\n' ';')" "$SAID"
same "and in the log, by itself and at the head of what the tests printed" \
  "$(tr '\n' ';' < "$M/log/left-out")$(head -n 2 "$M/log/test" | tr '\n' ';')" "$SAID$SAID"
fresh; start "$TAG" --repo "$REPO" --skip-test a_test --publish
same "with --publish it is said before the address, which stays the last line" "$RC $(tail -n 2 "$SCREEN" | tr '\n' ';')" \
  "0 left out by --skip-test: a_test;   https://github.example/releases/tag/$UNSIGNED;"

echo "== build-mac.sh: the tag and its release"
fresh; echo "$TAG commit $OTHER" > "$S/repo/tags"; make_public
stopped "the tag is another commit on GitHub" "they are not the same"; unbuilt "another commit on GitHub: nothing is built"
fresh; start "$TAG-2" --repo "$REPO" --publish
stopped "a tag GitHub has and the checkout has not" "has no tag $TAG-2"; unbuilt "no tag in the checkout: nothing is built"
fresh; rm -r "$S/repo/releases/$TAG"; make_public
stopped "no release of the tag yet" "has no release $TAG"; unbuilt "no release yet: nothing is built"
no_work_dir "no release yet: the work directory is taken away again, so the next start is not refused"
tmp_gone "no release yet: the temporary directory is removed"
fresh; echo true > "$S/repo/releases/$TAG/draft"; make_public
stopped "a release that is still a draft" "is not published with exactly"; unbuilt "a draft: nothing is built"

echo "== build-mac.sh: Xcode, Rust, the tests"
fresh; make_public FAKE_FAIL=xcodebuild
stopped "Xcode does not answer" "Xcode does not answer"
has "Xcode does not answer: it says what the operator runs for the licence" "$SCREEN" "xcodebuild -license accept"
no_work_dir "Xcode does not answer: nothing is cloned, and the work directory is taken away again"
fresh; make_public FAKE_RUSTC=1.96.0
stopped "another Rust than ci/linux/run.sh of the tag names" "this is not Rust 1.97.0"
hasnot "another Rust: nothing is fetched or tested" "$S/calls" "cargo ["
fresh; make_public FAKE_FAIL=cargo-test
stopped "a red test" "the workspace tests are red"
hasnot "a red test: package.sh is not run" "$S/calls" "package.sh"
same "a red test: out is empty, so sign-mac.sh finds no archive" "$(ls -A "$M/out")" ""
has "a red test: the work directory stays, with what the tests printed" "$M/log/test" "test result: FAILED"
tmp_gone "a red test: the temporary directory is removed"

echo "== build-mac.sh: what came out"
fresh; make_public FAKE_FAIL=package
stopped "package.sh stops" "package.sh did not make the archive"
fresh; make_public FAKE_FAIL=maturin
stopped "maturin cannot be fetched" "wheel.sh could not get maturin"
fresh; make_public FAKE_FAIL=wheel
stopped "wheel.sh fails" "wheel.sh did not make the wheel"
fresh; make_public FAKE_BUILT_COMMIT="$OTHER"
stopped "an archive of another commit" "does not hold exactly"
fresh; make_public FAKE_BUILT_RELEASE=none
stopped "an archive of no release" "does not say \"release: $TAG\""
fresh; make_public FAKE_PLEDGE="pledge 0.0.0 (release $TAG-2, built from $SHORT)"
stopped "a pledge that says another release" "which is not the release $TAG"
hasnot "a pledge that says another release: no digest is printed" "$SCREEN" "client_release"

echo "== build-mac.sh: mac-unsigned-TAG"
fresh; mkdir "$S/repo/releases/$UNSIGNED"; make_public
stopped "there is a release mac-unsigned-TAG (a draft too)" "has a release $UNSIGNED already"; unbuilt "a release mac-unsigned-TAG: nothing is built"
fresh; echo "$UNSIGNED commit $OTHER" >> "$S/repo/tags"; make_public
stopped "there is a tag mac-unsigned-TAG" "has a tag $UNSIGNED already"; unbuilt "a tag mac-unsigned-TAG: nothing is built"
fresh; mkdir "$S/repo/releases/$MAC"; make_public
same "a release mac-TAG is no reason to stop" "$RC" 0
fresh; make_public FAKE_UPLOAD=changed
same "another archive in the draft than the one whose digest was printed: exit code 1" "$RC" 1
hasnot "and it is not published" "$S/calls" "[release] [edit]"
same "and the draft stays a draft" "$(cat "$S/repo/releases/$UNSIGNED/draft")" true

# -- sign-mac.sh -----------------------------------------------------------------------------------------------------------
echo "== sign-mac.sh: a run without --publish"
signable; sign
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
PROGRAM="codesign --force
codesign --verify
codesign --display"
UNTIL_SPCTL="security
security
$PROGRAM
$PROGRAM
$PROGRAM
pledge --version
pkgbuild
pkgutil
xcrun notarytool submit
xcrun stapler staple
xcrun stapler validate
spctl"
same "the order of the calls: nothing is fetched, and no attestation is asked for" "$(order)" "$UNTIL_SPCTL"
unpublished "without --publish nothing is published"
for p in pledge pact preserve; do
  has "$p is signed under its own identifier, with the hardened runtime and a timestamp, by the identity's hash" "$S/calls" \
    "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.$p] [--sign] [$APP_HASH] [$W/signed/$p]"
done
has "pkgbuild: the package's identifier, the place, the owner, the Installer identity as one argument, a timestamp" "$S/calls" \
  "pkgbuild [--root] [$W/payload] [--identifier] [de.c-it-work.procession.pkg] [--install-location] [/] [--ownership] [recommended] [--sign] [$INST] [--timestamp] [$PKG]"
hasnot "no script goes into the package" "$S/calls" "[--scripts]"
same "the payload: the three programs, mode 0755, and nothing else" "$(tr '\n' ';' < "$S/payload")" \
  "755 .;755 ./usr;755 ./usr/local;755 ./usr/local/bin;755 ./usr/local/bin/pact;755 ./usr/local/bin/pledge;755 ./usr/local/bin/preserve;"
same "the programs in the package are the signed copies" "$(tr '\n' ';' < "$S/payload-signed")" \
  "# signed as de.c-it-work.procession.pledge;# signed as de.c-it-work.procession.pact;# signed as de.c-it-work.procession.preserve;"
has "the notary: the profile's name as one argument, --wait, JSON" "$S/calls" \
  "xcrun [notarytool] [submit] [$PKG] [--keychain-profile] [$PROFILE] [--wait] [--output-format] [json]"
has "Gatekeeper is asked about the installation" "$S/calls" "spctl [--assess] [--type] [install] [--verbose] [$PKG]"
same "the package has its ticket" "$(tail -n 1 "$PKG")" ticket
DIGEST=$(shasum -a 256 < "$PKG" | cut -d ' ' -f 1)
has "the digest printed is the stapled package's" "$SCREEN" "   sha256:$DIGEST"
has "the line for the site's pin" "$SCREEN" "   \"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$DIGEST\"}"
has "what pledge says is printed" "$SCREEN" "   pledge 0.0.0 (release $TAG, built from $SHORT)"
has "it says that this digest is not the one to pin" "$SCREEN" "pin that one"
same "nothing is written outside the work directory" "$(cd "$H" && find . -mindepth 1 -maxdepth 3 | LC_ALL=C sort | tr '\n' ' ')" \
  "./procession-archives ./procession-archives/$TAG ./procession-archives/$TAG/mac ./procession-archives/$TAG/mac-build "
check "what build-mac.sh left is as it was" diff -r "$T/built" "$B"
same "the work directory is the account's only" "$(stat -f %Lp "$W")" 700
check "the unpacked archive still checks" sh -c "cd '$W/unpacked/$NAME' && shasum -a 256 -c SHA256SUMS"
sign
same "a second run does not start: the directory is the first one's" "$RC $(shasum -a 256 < "$PKG" | cut -d ' ' -f 1)" "2 $DIGEST"

echo "== sign-mac.sh: a run with --publish"
signable; publish
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
same "the order: the draft, the fetch back, the publishing" "$(order)" "$UNTIL_SPCTL
gh release create
gh release download
gh release edit
gh release view"
has "the draft is mac-TAG, of the tag's commit, with the package and SHA256SUMS" "$S/calls" \
  "gh [release] [create] [$MAC] [procession-$TAG-arm64.pkg] [SHA256SUMS] [--repo] [$REPO] [--draft] [--target] [$COMMIT] [--title] [$MAC]"
DIGEST=$(shasum -a 256 < "$S/repo/releases/$MAC/assets/procession-$TAG-arm64.pkg" | cut -d ' ' -f 1)
has "the digest printed is the published package's" "$SCREEN" "   sha256:$DIGEST"
same "SHA256SUMS is of the package" "$(cat "$S/repo/releases/$MAC/assets/SHA256SUMS")" "$DIGEST  procession-$TAG-arm64.pkg"
same "its address is the last line" "$(tail -n 1 "$SCREEN")" "   https://github.example/releases/tag/$MAC"

echo "== sign-mac.sh: an annotated tag"
signable; echo "$TAG tag 1111111111111111111111111111111111111111" > "$S/repo/tags"
echo "object 1111111111111111111111111111111111111111 commit $COMMIT" > "$S/repo/objects"; sign
same "the commit it stands for is the one that counts" "$RC" 0

echo "== sign-mac.sh: what does not start"
start() { run sh "$COPY" "$@"; }
for t in v1 mac-release-1 release- release-a/b 'release-a b' "release-$(printf '%060d' 1)"; do
  signable; start "$t" --repo "$REPO" --team "$TEAM" --profile p; refused "the tag '$t'" "TAG"
done
signable; start "$TAG" --team "$TEAM" --profile p; refused "no --repo" "--repo"
signable; start "$TAG" --repo "$REPO" --profile p; refused "no --team" "--team"
signable; start "$TAG" --repo "$REPO" --team "$TEAM"; refused "no --profile" "--profile"
signable; start "$TAG" --repo "$REPO" --team "$TEAM" --profile p --password hunter2
refused "an option for a secret" "does not have"
hasnot "and what was given for it is not printed" "$SCREEN" hunter2
signable; mkdir -p "$W"; echo old > "$W/old"; sign
refused "a work directory that is not empty" "is not empty"
same "what lies in it is untouched" "$(ls "$W")" old
signable; mkdir -p "$T/$N/elsewhere"; ln -s "$T/$N/elsewhere" "$W"; sign
refused "a work directory that is a link" "is not a directory"
signable; mkdir -p "$W"; sign
same "an empty work directory is taken" "$RC" 0

echo "== sign-mac.sh: the archive is not the one build-mac.sh makes of the tag"
signable; echo "$TAG-2 commit $COMMIT" > "$S/repo/tags"; publish
stopped "no such tag" "has no tag $TAG"; unsigned "no such tag: nothing is signed"
signable; publish FAKE_FAIL=gh-tags
stopped "the tags cannot be read" "cannot read the tags"
fresh; publish
stopped "no archive: build-mac.sh has not run" "sh ci/package/build-mac.sh $TAG --repo $REPO"; unsigned "no archive: nothing is signed"
signable; built "$B" FAKE_BUILT_COMMIT="$OTHER"; publish
stopped "an archive of another commit" "sh ci/package/build-mac.sh $TAG --repo $REPO"; unsigned "an archive of another commit: nothing is signed"
signable; echo "$TAG commit $ALMOST" > "$S/repo/tags"; publish
stopped "a BUILD-INFO of another commit than GitHub's tag names" "BUILD-INFO"; unsigned "a BUILD-INFO of another commit: nothing is signed"
signable; built "$B" FAKE_BUILT_RELEASE=none; publish
stopped "an archive of no release" "does not say \"release: $TAG\""; unsigned "an archive of no release: nothing is signed"
signable; echo changed >> "$B/$NAME.tar.gz"; publish
stopped "another archive than the SHA256SUMS beside it names" "is not the file"; unsigned "another archive: nothing is signed"
signable; built "$B" FAKE_BUILT=tampered; publish
stopped "a program that the archive's own SHA256SUMS does not name" "are not the ones its SHA256SUMS names"

echo "== sign-mac.sh: the identities"
signable; echo "  4) EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE \"Developer ID Application: Example Works Two ($TEAM)\"" >> "$S/identities-codesigning"; publish
stopped "two Application identities of the team" "has 2 identities"; unsigned "two Application identities: neither is taken"
has "two Application identities: the list is shown" "$SCREEN" "    |   4) EEEE"
signable; sed -i '' "/$APP_HASH/d" "$S/identities-codesigning"; publish
stopped "no Application identity of the team" "has 0 identities"; unsigned "no Application identity: no other one is taken"
signable; echo "  5) FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF \"$INST\"" >> "$S/identities"; publish
stopped "two Installer identities of the team" "has 2 identities"; unsigned "two Installer identities: nothing is signed"

echo "== sign-mac.sh: the signatures read back"
for s in "Identifier=de.c-it-work.procession.other" "TeamIdentifier=OTHER12345" "Authority=Developer ID Application: Other ($TEAM)" \
  "flags=0x0(none)" "flags=0x10002(adhoc,runtime)"; do
  signable; publish FAKE_SIG="$s"; stopped "a program with $s" "pledge is"
done
signable; publish FAKE_NO_STAMP=sig; stopped "a program without a trusted timestamp" "no trusted timestamp"
signable; publish FAKE_NO_STAMP=pkg; stopped "a package without a trusted timestamp" "no trusted timestamp"
signable; publish FAKE_PKG_SIGNER="Developer ID Installer: Other (OTHER12345)"; stopped "a package of another signer" "is not signed by"

echo "== sign-mac.sh: the version"
for v in "release release-2026-11-29, built from $SHORT" "no release, built from $SHORT" \
  "release $TAG-2, built from $SHORT" "release $TAG, built from ba9876543210"; do
  signable; built "$B" FAKE_PLEDGE="pledge 0.0.0 ($v)"; publish
  stopped "a pledge that says: $v" "which is not the release $TAG"
  hasnot "a pledge that says: $v: no package is made" "$S/calls" "pkgbuild "
done

echo "== sign-mac.sh: the notary and Gatekeeper"
signable; publish FAKE_NOTARY=Invalid
stopped "Invalid, with exit code 0" "status Invalid"
has "Invalid: the submission is named" "$SCREEN" "submission: 11111111-2222-3333-4444-555555555555"
has "Invalid: what the notary found is shown" "$SCREEN" "stand-in: what the notary found"
hasnot "Invalid: nothing is stapled" "$S/calls" "stapler] [staple"
hasnot "Invalid: no digest is printed" "$SCREEN" "sha256:"
signable; publish FAKE_SPCTL="Developer ID"; stopped "Gatekeeper's accepted from another source" "Gatekeeper does not say"

echo "== sign-mac.sh: a stop after codesign leaves nothing published"
while IFS='|' read -r f words; do
  signable; publish FAKE_FAIL="$f"; stopped "$f fails" "$words"
  hasnot "$f fails: no digest is printed" "$SCREEN" "client_release"
done <<'CALLS'
codesign-sign|codesign did not sign pledge
codesign-verify|the signature of pledge does not verify
codesign-display|codesign cannot show the signature of pledge
pkgbuild|pkgbuild did not make the package
check-signature|the signature of the package does not check
submit|the notary did not accept the package: status Accepted, exit code 1
staple|the ticket was not stapled
validate|the stapled ticket does not validate
spctl|Gatekeeper does not accept the package
CALLS

echo "== sign-mac.sh: mac-TAG"
signable; mkdir "$S/repo/releases/$MAC"; publish
stopped "there is a release mac-TAG (a draft too)" "has a release $MAC already"; unsigned "a release mac-TAG: nothing is signed"
signable; echo "$MAC commit $OTHER" >> "$S/repo/tags"; publish
stopped "there is a tag mac-TAG" "has a tag $MAC already"; unsigned "a tag mac-TAG: nothing is signed"
signable; echo "$MAC-2 commit $OTHER" >> "$S/repo/tags"; mkdir "$S/repo/releases/$MAC-2"; publish
same "a release and a tag whose names only begin like it are no reason to stop" "$RC" 0
signable; publish FAKE_FAIL=gh-releases; stopped "the releases cannot be read" "cannot read the releases"
signable; publish FAKE_LATE_RELEASE="$MAC"; stopped "a release mac-TAG that appears during the run" "has a release $MAC already"
signable; publish FAKE_FAIL=gh-create
hasnot "the upload fails: nothing is published" "$S/calls" "[release] [edit]"
has "the upload fails: that is what the STOP line says" "$SCREEN" "STOP: the draft of $MAC was not made whole"
has "the upload fails: the draft that may be left is named" "$SCREEN" "NOT DONE: nothing was published; a draft may be left"
signable; publish FAKE_UPLOAD=changed
same "another package in the draft than the one whose digest was printed: exit code 1" "$RC" 1
hasnot "and it is not published" "$S/calls" "[release] [edit]"
same "and the draft stays a draft" "$(cat "$S/repo/releases/$MAC/draft")" true
signable; publish FAKE_FAIL=gh-edit
has "the publishing fails: it says that the outcome is not known" "$SCREEN" "NOT DONE: whether $MAC is published is not known"
has "the publishing fails: that is what the STOP line says" "$SCREEN" "STOP: the draft was not published"

echo
if [ "$FAILED" = 0 ]; then echo "ALL PASSED ($COUNT checks). None of them ran a tool of Apple's, gh, cargo or the real package.sh."; else echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; fi
