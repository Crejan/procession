#!/bin/sh
# Tests of build-mac.sh's and sign-mac.sh's own flow, on a Mac, against stand-ins for Apple's tools, gh, cargo, rustc, mktemp,
# package.sh and wheel.sh (fake-mac-tools.sh):
#   sh ci/package/tests/run-tests.sh
# What each finds itself when it is given no value (mac-values.sh), what each refuses, in which order it calls what, with which arguments, what it prints, and that nothing is published after a
# STOP. WHAT THIS DOES NOT TEST: anything of Apple, GitHub, cargo or the real package.sh. The stand-ins do not model them: that
# xcodebuild, codesign, pkgbuild, the notary, the stapler, Gatekeeper, gh or cargo take these arguments and answer like this,
# and that the workspace builds and packs on a Mac, is shown by the operator's first run only.
# Each script runs as a copy in which the one line that fixes its PATH puts the stand-ins first, so that none of the real
# tools is reached. git, shasum, plutil, tar, awk, sed and the like are the real ones. The copies lie in a repository made
# here, which build-mac.sh clones: its package.sh and wheel.sh are the stand-in.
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
for f in "$SIGN" "$BUILD" "$HERE/../mac-values.sh" "$HERE/../../../crates/p-ledge/mac/hand-test/found.sh" "$HERE/../package.sh" "$HERE/run-tests.sh" "$HERE/fake-mac-tools.sh" "$HERE/../../../crates/p-ledge/mac/package/preinstall" \
  "$HERE/../../../crates/p-ledge/mac/package/postinstall" "$HERE/../../../crates/p-ledge/mac/package/uninstall.sh"; do check "sh -n ${f##*/}" sh -n "$f"; done

echo "== the package form's constants: package.sh and sign-mac.sh keep the same ones"
PKGSH=$HERE/../package.sh
same "the holder identifier is the signing identifier of pledge and .holder" "$(sed -n 's/^MAC_HOLDER_ID=//p' "$PKGSH")" "$(sed -n 's/^IDENTIFIERS=//p' "$SIGN").pledge.holder"
same "the identifier of pledge, which the holder answers" "$(sed -n 's/^MAC_CALLER_ID=//p' "$PKGSH")" "$(sed -n 's/^IDENTIFIERS=//p' "$SIGN").pledge"
same "the identifier of preserve's snapshot helper" "$(sed -n 's/^MAC_PRESERVE_HELPER_ID=//p' "$PKGSH")" "$(sed -n 's/^IDENTIFIERS=//p' "$SIGN").preserve.helper"
same "where the package puts preserve's snapshot helper" "$(sed -n 's/^MAC_PRESERVE_HELPER_PROGRAM=//p' "$PKGSH")" "/usr/local/libexec/preserve/preserve-helper"
same "the launch agent of preserve serve is preserve's identifier and .serve, in both" "$(sed -n 's/^MAC_PRESERVE_SERVE_ID=//p' "$PKGSH")" "$(sed -n 's/^IDENTIFIERS=//p' "$SIGN").preserve.serve"
same "preserve, which that agent runs, is the same in both" "$(sed -n 's/^MAC_PRESERVE_PROGRAM=//p' "$PKGSH")" "$(sed -n 's/^PRESERVE_PROGRAM=//p' "$SIGN")"
check "and the property list of the commit names it" grep -qF '<string>/usr/local/bin/preserve</string>' "$HERE/../../../crates/p-reserve/mac/package/de.c-it-work.procession.preserve.serve.plist"
same "the apps are the same in package.sh, build-mac.sh and sign-mac.sh" "$(sed -n 's/^MAC_APPS=//p' "$PKGSH") $(sed -n 's/^APPS=//p' "$BUILD")" "$(sed -n 's/^APPS=//p' "$SIGN") $(sed -n 's/^APPS=//p' "$SIGN")"
same "and uninstall.sh removes those" "\"$(sed -n 's/^for app in \(.*\); do$/\1/p' "$HERE/../../../crates/p-ledge/mac/package/uninstall.sh")\"" "$(sed -n 's/^APPS=//p' "$SIGN")"
check "pledge's app's identifier is the one control.sock's rules name" grep -qF 'PLEDGE_APP: &str = "de.c-it-work.procession.pledge.app";' "$HERE/../../../crates/p-ledge/src/control_rules.rs"
check "and the one its Info.plist names" grep -qF '<string>de.c-it-work.procession.pledge.app</string>' "$HERE/../../../mac/apps/bundle/pledge.plist"
check "preserve's app's identifier is the one control.sock's rules name" grep -qF 'PRESERVE_APP: &str = "de.c-it-work.procession.preserve.app";' "$HERE/../../../crates/p-ledge/src/control_rules.rs"
check "and the one its Info.plist names" grep -qF '<string>de.c-it-work.procession.preserve.app</string>' "$HERE/../../../mac/apps/bundle/preserve.plist"
same "the directory the package fixes" "$(sed -n 's/^MAC_LIBEXEC=//p' "$PKGSH")" "$(sed -n 's/^LIBEXEC=//p' "$SIGN")"
same "the holder's program in its bundle" "$(sed -n 's/^MAC_HOLDER_PROGRAM=[$]MAC_LIBEXEC//p' "$PKGSH")" "$(sed -n 's/^HOLDER_PROGRAM=[$]LIBEXEC//p' "$SIGN")"
same "the dialog's place" "$(sed -n 's/^MAC_DIALOG=[$]MAC_LIBEXEC//p' "$PKGSH")" /pledge-dialog
same "the launch agent of pledge serve is pledge's identifier and .serve, in both" "$(sed -n 's/^MAC_SERVE_ID=[$]MAC_CALLER_ID//p' "$PKGSH")" "$(sed -n 's/^SERVE_ID=[$]IDENTIFIERS[.]pledge//p' "$SIGN")"
same "pledge, which that agent runs, is the same in both" "$(sed -n 's/^MAC_PLEDGE_PROGRAM=//p' "$PKGSH")" "$(sed -n 's/^PLEDGE_PROGRAM=//p' "$SIGN")"
same "the Mach service for bound keys is pledge's identifier and .bound, in both" "$(sed -n 's/^MAC_BOUND_SERVICE=[$]MAC_CALLER_ID//p' "$PKGSH")" "$(sed -n 's/^BOUND_SERVICE=[$]IDENTIFIERS[.]pledge//p' "$SIGN")"
check "the property list of pledge serve names that service" grep -qF '<key>de.c-it-work.procession.pledge.bound</key>' "$HERE/../../../crates/p-ledge/mac/service/serve.plist.in"
check "and it is the one pledge serves" grep -qF 'SERVICE: &str = "de.c-it-work.procession.pledge.bound";' "$HERE/../../../crates/p-ledge/src/bound_service.rs"
same "the Mach service for the backup target is pledge's identifier and .target, in both" "$(sed -n 's/^MAC_TARGET_SERVICE=[$]MAC_CALLER_ID//p' "$PKGSH")" "$(sed -n 's/^TARGET_SERVICE=[$]IDENTIFIERS[.]pledge//p' "$SIGN")"
check "the property list of pledge serve names that service too" grep -qF '<key>de.c-it-work.procession.pledge.target</key>' "$HERE/../../../crates/p-ledge/mac/service/serve.plist.in"
check "pledge serves it" grep -qF 'SERVICE: &str = "de.c-it-work.procession.pledge.target";' "$HERE/../../../crates/p-ledge/src/target_service.rs"
check "and preserve asks there" grep -qF 'SERVICE: &str = "de.c-it-work.procession.pledge.target";' "$HERE/../../../crates/p-reserve/src/site.rs"
check "sign-mac.sh looks for the line package.sh writes" grep -qF 'package form: holder $HOLDER_ID, dialog $LIBEXEC/pledge-dialog' "$SIGN"
check "package.sh writes that line" grep -qF 'package form: holder $FORM_HOLDER, dialog $FORM_DIALOG' "$PKGSH"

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

# The key holder's provisioning profile as the stand-ins read it: a property list in plain text (security cms is a stand-in).
profile_file() {
  cat > "$1" <<PROFILE_FILE
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
<key>Name</key><string>$2</string>
<key>TeamIdentifier</key><array><string>$3</string></array>
<key>ExpirationDate</key><date>$4</date>
</dict>
</plist>
PROFILE_FILE
}
HP=$T/holder.provisionprofile
profile_file "$HP" "pledge holder" "$TEAM" 2099-01-01T00:00:00Z
profile_file "$T/other-team.provisionprofile" "pledge holder" OTHER12345 2099-01-01T00:00:00Z
profile_file "$T/expired.provisionprofile" "pledge holder" "$TEAM" 2001-01-01T00:00:00Z
HOLDER_ID=de.c-it-work.procession.pledge.holder
SERVE_ID=de.c-it-work.procession.pledge.serve
LIBEXEC=/usr/local/libexec/pledge
BIN=$T/bin
mkdir "$BIN"
for tool in gh security codesign pkgbuild productsign pkgutil xcrun spctl curl xcodebuild swift xcode-select cargo rustc mktemp package.sh wheel.sh; do
  cp "$HERE/fake-mac-tools.sh" "$BIN/$tool"; chmod 0755 "$BIN/$tool"
done
SYSTEM=/usr/bin:/bin:/usr/sbin:/sbin
# The checkout the scripts lie in: the tag on its first commit, a later commit checked out, a file that is in no commit.
CHECKOUT=$T/checkout
MAKE=$CHECKOUT/ci/package/build-mac.sh
COPY=$CHECKOUT/ci/package/sign-mac.sh
mkdir -p "$CHECKOUT/ci/package" "$CHECKOUT/ci/linux" "$CHECKOUT/crates/p-ledge/mac/hand-test"
cp "$HERE/../mac-values.sh" "$CHECKOUT/ci/package/mac-values.sh"
cp "$HERE/../../../crates/p-ledge/mac/hand-test/found.sh" "$CHECKOUT/crates/p-ledge/mac/hand-test/found.sh"
sed "s|^PATH=$SYSTEM\$|PATH=$BIN:$SYSTEM|" "$SIGN" > "$COPY"
same "sign-mac.sh: the tools come from the system's directories only, and the copy differs in that one line" "$(diff "$SIGN" "$COPY" | grep -c '^>')" 1
sed "s|^PATH=$SYSTEM\$|PATH=$BIN:$SYSTEM|" "$BUILD" > "$MAKE"
same "build-mac.sh: the same, and cargo's directory comes after them" "$(diff "$BUILD" "$MAKE" | grep -c '^>') $(grep -c "^BUILD_PATH=[$]PATH:" "$BUILD")" "1 1"
cp "$HERE/fake-mac-tools.sh" "$CHECKOUT/ci/package/package.sh"
cp "$HERE/fake-mac-tools.sh" "$CHECKOUT/ci/package/wheel.sh"
echo "RUST=1.97.0" > "$CHECKOUT/ci/linux/run.sh"
g() { git -C "$CHECKOUT" -c user.name=t -c user.email=t@example.org -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
if ! { g -c init.defaultBranch=agent/test init -q . && g add ci crates && g commit -q -m "the release" && g tag "$TAG" \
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
  env FAKE_STATE="$T/scratch" FAKE_BUILT_COMMIT="$COMMIT" "$@" sh "$BIN/package.sh" --release "$TAG" --team "$TEAM" --holder-profile "${BUILT_WITH:-$HP}" \
    --out "$dir" > /dev/null < /dev/null \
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
# run [VARIABLE=VALUE...] COMMAND...: one run; its output in SCREEN, its exit code in RC, a typed line on its standard input
# (the file TYPED names, where it is set).
# The kernel ends a run that loops: no file over 1 MiB (macOS's /bin/sh counts -f in KiB), no process over 10 s of CPU. Such a
# run is a failed case.
echo "typed at the terminal" > "$T/typed"
run() {
  SCREEN=$T/$N/screen
  # shellcheck disable=SC3045 # -t is not POSIX; the /bin/sh of macOS, where this runs, has it.
  ( ulimit -f 1024 && ulimit -t 10 || exit 99; exec env PATH="$BIN:$SYSTEM" HOME="$H" FAKE_STATE="$S" "$@" ) > "$SCREEN" 2>&1 < "${TYPED:-$T/typed}"
  RC=$?
  case "$RC" in
    99) echo "STOP: the limits of a run cannot be set: nothing more is run"; exit 2 ;;
    152|153) bad "the script did not end: the kernel stopped it at its limit of CPU or of file size (exit code $RC), in case $N" ;;
  esac
}
# sign: a run of sign-mac.sh with every option but --publish. publish [VARIABLE=VALUE...]: with it.
# PROFILE_FILE is the key holder's profile it is given (default: the one the archive was built with).
sign() { run sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE" --holder-profile "${PROFILE_FILE:-$HP}"; }
publish() { run "$@" sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE" --holder-profile "${PROFILE_FILE:-$HP}" --publish; }
# make: a run of build-mac.sh without --publish. make_public [VARIABLE=VALUE...]: with it.
make() { run sh "$MAKE" "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile "$HP"; }
make_public() { run "$@" sh "$MAKE" "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile "$HP" --publish; }
# The calls by their names, one per line.
order() {
  sed -E -n -e 's/^(gh|xcrun) \[([^]]*)\] \[([^]]*)\].*/\1 \2 \3/p' -e 's/^(codesign|xcodebuild|swift|rustc|cargo) \[([^]]*)\].*/\1 \2/p' \
    -e 's/^(pkgbuild|pkgutil|spctl|security|productsign|curl|xcode-select|package\.sh|wheel\.sh)( .*)?$/\1/p' -e '/^pledge /p' "$S/calls" \
    | grep -Ev '^xcrun --find|^gh api'
}
unpublished() { if grep -qE '^gh \[release\] \[(create|edit|upload|delete)' "$S/calls" 2> /dev/null; then bad "$1: $(grep '^gh .release' "$S/calls" | tr '\n' ' ')"; else ok "$1"; fi; }
unsigned() { if grep -qE '^(codesign|pkgbuild|productsign) ' "$S/calls" 2> /dev/null; then bad "$1: $(grep -E '^(codesign|pkgbuild)' "$S/calls" | head -n 1)"; else ok "$1"; fi; }
unbuilt() { if grep -qE '^(xcodebuild|swift|rustc|cargo|package\.sh|wheel\.sh) ' "$S/calls" 2> /dev/null; then bad "$1: $(grep -E '^(xcodebuild|rustc|cargo|package|wheel)' "$S/calls" | head -n 1)"; else ok "$1"; fi; }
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
swift --version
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
has "package.sh is given the tag, the team, the key holder's profile and the out directory" "$S/calls" \
  "package.sh [--offline] [--release] [$TAG] [--team] [$TEAM] [--holder-profile] [$HP] [--out] [$M/out]"
GIVEN="pwd=$M/src target=$M/src/target developer=$XCODE locale=${LC_ALL-unset} tmp=700 stdin=0"
same "the build runs in the clone, builds there, with Xcode's directory, the locale of the start, the run's own TMPDIR (0700), no standard input" \
  "$(tr '\n' ';' < "$S/env")" "xcodebuild developer=$XCODE;cargo fetch $GIVEN;cargo test $GIVEN;package.sh $GIVEN;wheel.sh $GIVEN;wheel.sh $GIVEN;"
has "wheel.sh fetches maturin into the clone's target" "$S/calls" "wheel.sh [--fetch] [$M/src/target/maturin]"
has "and builds with it, offline, into a directory of its own" "$S/calls" \
  "wheel.sh [--offline] [--maturin] [$M/src/target/maturin/bin/maturin] [--out] [$M/wheel]"
has "the temporary directory is asked for under /tmp, with a short name" "$S/calls" "mktemp [-d] [/tmp/pb.XXXXXX]"
tmp_gone "and it is removed at the end"
same "the clone is at the tag's commit, not at the checkout's" "$(git -C "$M/src" rev-parse HEAD)" "$COMMIT"
same "and holds nothing of the checkout that is not in that commit" "$(names "$M/src")" ".git ci crates "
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
fresh; start "$TAG"; refused "no --repo and no remote on GitHub" "names a repository on github.com"
fresh; start "$TAG" --repo "$REPO" --token x; refused "an option it does not have" "does not have"
fresh; start "$TAG" --repo "$REPO" --team team1 --holder-profile "$HP"; refused "a team that is no team's id" "--team takes a team's id"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile holder.provisionprofile; refused "a profile that is no absolute path" "absolute path"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile "$T/none.provisionprofile"; refused "a profile that is not there" "no readable file"
fresh; mkdir -p "$M"; echo old > "$M/old"; make
refused "a work directory that is not empty" "is not empty"
same "what lies in it is untouched" "$(ls "$M")" old
for t in a-b 'a b' 'a*' ''; do
  fresh; start "$TAG" --repo "$REPO" --skip-test "$t"; refused "--skip-test '$t'" "--skip-test takes the full name"
done
fresh; start "$TAG" --repo "$REPO" --skip-test; refused "--skip-test without a name" "--skip-test needs"

echo "== build-mac.sh: --skip-test"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile "$HP" --skip-test a_test --skip-test of::a_module::tests::one
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
SAID="left out by --skip-test: a_test;left out by --skip-test: of::a_module::tests::one;"
has "each name is handed to the test programs as a skip of the whole name" "$S/calls" \
  "cargo [test] [--workspace] [--locked] [--offline] [--no-fail-fast] [--] [--exact] [--skip] [a_test] [--skip] [of::a_module::tests::one]"
same "it is said at the test step" "$(sed -n '/^== 5\./,/^== 6\./p' "$SCREEN" | grep '^left out' | tr '\n' ';')" "$SAID"
same "and again before the last line" "$(tail -n 3 "$SCREEN" | sed '$d' | tr '\n' ';')" "$SAID"
same "and in the log, by itself and at the head of what the tests printed" \
  "$(tr '\n' ';' < "$M/log/left-out")$(head -n 2 "$M/log/test" | tr '\n' ';')" "$SAID$SAID"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM" --holder-profile "$HP" --skip-test a_test --publish
same "with --publish it is said before the address, which stays the last line" "$RC $(tail -n 2 "$SCREEN" | tr '\n' ';')" \
  "0 left out by --skip-test: a_test;   https://github.example/releases/tag/$UNSIGNED;"

echo "== build-mac.sh: the tag and its release"
fresh; echo "$TAG commit $OTHER" > "$S/repo/tags"; make_public
stopped "the tag is another commit on GitHub" "they are not the same"; unbuilt "another commit on GitHub: nothing is built"
fresh; start "$TAG-2" --repo "$REPO" --team "$TEAM" --holder-profile "$HP" --publish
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
fresh; make_public FAKE_FAIL=swift
stopped "swift does not answer" "swift does not answer"
hasnot "swift does not answer: nothing is fetched or tested" "$S/calls" "cargo ["
fresh; make_public FAKE_RUSTC=1.96.0
stopped "another Rust than ci/linux/run.sh of the tag names" "this is not Rust 1.97.0"
hasnot "another Rust: nothing is fetched or tested" "$S/calls" "cargo ["
fresh; make_public FAKE_FAIL=cargo-test
same "a red test is reported and the build goes on: exit code 0" "$RC" 0
has "a red test: it is reported, as one that does not stop the build" "$SCREEN" "RED, REPORTED, and they do not stop this build"
has "a red test: package.sh is run" "$S/calls" "package.sh"
has "a red test: the log has what the tests printed" "$M/log/test" "test result: FAILED"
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
fresh; make_public FAKE_PACKAGE_FORM=none
stopped "a pledge with no key holder built in" "has no line \"package form"
fresh; make_public FAKE_HOLDER_PROFILE=other
stopped "a key holder bundle with another profile than the file given" "is not the file $HP"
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
BUNDLE="codesign --force
codesign --verify
codesign --display
codesign --display"
UNTIL_SPCTL="security
security
security
$PROGRAM
$PROGRAM
$PROGRAM
$PROGRAM
$PROGRAM
$BUNDLE
$BUNDLE
$BUNDLE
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
has "the snapshot helper is signed under its own identifier, with the hardened runtime and a timestamp, by the identity's hash" "$S/calls" \
  "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.preserve.helper] [--sign] [$APP_HASH] [$W/signed/preserve-helper]"
has "pkgbuild: the package's identifier, the place, the owner, the Installer identity as one argument, a timestamp" "$S/calls" \
  "pkgbuild [--root] [$W/payload] [--component-plist] [$W/components.plist] [--scripts] [$W/scripts] [--identifier] [de.c-it-work.procession.pkg] [--install-location] [/] [--ownership] [recommended] [--sign] [$INST] [--timestamp] [$PKG]"
has "the scripts of the package are the two that load and end the services" "$S/calls" "[--scripts] [$W/scripts]"
same "and they are the two" "$(tr '\n' ' ' < "$S/scripts")" "postinstall preinstall "
APP_IN=./usr/local/libexec/pledge/pledge-key-holder.app
OWN=./Applications/pledge.app
PRE=./Applications/preserve.app
PRESERVE_HELPER_ID=de.c-it-work.procession.preserve.helper
same "the payload: the three programs in /usr/local/bin, the key holder, the dialog and the removal in /usr/local/libexec/pledge, the snapshot helper in /usr/local/libexec/preserve, the four property lists of the agents and the one of the helper's daemon, the two apps in /Applications (whose directory keeps the mode a Mac has), and nothing else" \
  "$(tr '\n' ';' < "$S/payload")" \
  "755 .;775 ./Applications;755 $OWN;755 $OWN/Contents;644 $OWN/Contents/Info.plist;755 $OWN/Contents/MacOS;755 $OWN/Contents/MacOS/pledge-app;755 $OWN/Contents/Resources;644 $OWN/Contents/Resources/pledge.icns;755 $PRE;755 $PRE/Contents;644 $PRE/Contents/Info.plist;755 $PRE/Contents/MacOS;755 $PRE/Contents/MacOS/preserve-app;755 $PRE/Contents/Resources;644 $PRE/Contents/Resources/preserve.icns;755 ./Library;755 ./Library/LaunchAgents;644 ./Library/LaunchAgents/$HOLDER_ID.asking.plist;644 ./Library/LaunchAgents/$HOLDER_ID.automatic.plist;644 ./Library/LaunchAgents/$SERVE_ID.plist;644 ./Library/LaunchAgents/de.c-it-work.procession.preserve.serve.plist;755 ./Library/LaunchDaemons;644 ./Library/LaunchDaemons/$PRESERVE_HELPER_ID.plist;755 ./usr;755 ./usr/local;755 ./usr/local/bin;755 ./usr/local/bin/pact;755 ./usr/local/bin/pledge;755 ./usr/local/bin/preserve;755 ./usr/local/libexec;755 ./usr/local/libexec/pledge;755 ./usr/local/libexec/pledge/pledge-dialog;755 $APP_IN;755 $APP_IN/Contents;644 $APP_IN/Contents/Info.plist;755 $APP_IN/Contents/MacOS;755 $APP_IN/Contents/MacOS/pledge-key-holder;644 $APP_IN/Contents/embedded.provisionprofile;755 ./usr/local/libexec/pledge/uninstall.sh;755 ./usr/local/libexec/preserve;755 ./usr/local/libexec/preserve/preserve-helper;"
same "the programs in the package are the signed copies" "$(tr '\n' ';' < "$S/payload-signed")" \
  "# signed as de.c-it-work.procession.pledge;# signed as de.c-it-work.procession.pact;# signed as de.c-it-work.procession.preserve;# signed as de.c-it-work.procession.dialog;# signed as de.c-it-work.procession.preserve.helper;# signed as de.c-it-work.procession.pledge.app;# signed as de.c-it-work.procession.preserve.app;"
has "the dialog program is signed under its own identifier, hardened runtime, timestamp" "$S/calls" \
  "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.dialog] [--sign] [$APP_HASH] [$W/signed/pledge-dialog]"
has "the key holder's bundle is signed under the holder identifier with the entitlements the archive holds" "$S/calls" \
  "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [$HOLDER_ID] [--entitlements] [$W/unpacked/$NAME/libexec/pledge-key-holder.entitlements] [--sign] [$APP_HASH] [$W/signed/pledge-key-holder.app]"
has "what the signed bundle carries is asked of the signature" "$S/calls" "codesign [--display] [--entitlements] [:-] [$W/signed/pledge-key-holder.app]"
# mac_package_signs_pledges_app_under_its_fixed_identifier_with_nothing_that_lets_code_in: the next two checks, and below
# the signed app that carries an entitlement and the app under another identifier.
has "pledge's app is signed as a bundle under its fixed identifier, hardened runtime, timestamp, and with no entitlements given" "$S/calls" \
  "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.pledge.app] [--sign] [$APP_HASH] [$W/signed/pledge.app]"
has "what the signed app carries is asked of the signature" "$S/calls" "codesign [--display] [--entitlements] [:-] [$W/signed/pledge.app]"
# mac_package_signs_preserves_app_under_its_fixed_identifier_with_nothing_that_lets_code_in: the next two checks, and below
# preserve's app that carries an entitlement and preserve's app under another identifier.
has "preserve's app is signed as a bundle under its fixed identifier, hardened runtime, timestamp, and with no entitlements given" "$S/calls" \
  "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.preserve.app] [--sign] [$APP_HASH] [$W/signed/preserve.app]"
has "what preserve's signed app carries is asked of the signature" "$S/calls" "codesign [--display] [--entitlements] [:-] [$W/signed/preserve.app]"
same "no bundle of the package is relocatable" \
  "$(grep -c '<key>BundleIsRelocatable</key><false/>' "$S/components") $(sed -n 's|^<key>RootRelativeBundlePath</key><string>\(.*\)</string>$|\1|p' "$S/components" | tr '\n' ' ')" \
  "3 usr/local/libexec/pledge/pledge-key-holder.app Applications/pledge.app Applications/preserve.app "
has "the profile read is the file given, through security" "$S/calls" "security [cms] [-D] [-i] [$HP]"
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
has "it says what it read of the key holder" "$SCREEN" "   the key holder: the profile in its bundle is $HP, its entitlements are the release's three"
has "and of its profile" "$SCREEN" "   the key holder's profile: team $TEAM, good until 2099-01-01T00:00:00Z"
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
signable; start "$TAG" --team "$TEAM" --profile p; refused "no --repo and no remote on GitHub" "names a repository on github.com"
signable; start "$TAG" --repo "$REPO" --team "$TEAM" --profile p --holder-profile holder.provisionprofile; refused "a holder profile that is no absolute path" "absolute path"
signable; start "$TAG" --repo "$REPO" --team "$TEAM" --profile p --holder-profile "$T/none.provisionprofile"; refused "a holder profile that is not there" "no readable file"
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
stopped "no archive: build-mac.sh has not run" "ci/package/build-mac.sh $TAG --repo $REPO"; unsigned "no archive: nothing is signed"
signable; built "$B" FAKE_BUILT_COMMIT="$OTHER"; publish
stopped "an archive of another commit" "ci/package/build-mac.sh $TAG --repo $REPO"; unsigned "an archive of another commit: nothing is signed"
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

echo "== sign-mac.sh: the key holder"
signable; built "$B" FAKE_PACKAGE_FORM=none; publish
stopped "a pledge with no key holder built in" "package form"; unsigned "no package form: nothing is signed"
signable; built "$B" FAKE_PRESERVE=noengine; publish
stopped "a preserve without its repository engine" "repository engine"; unsigned "no engine: nothing is signed"
signable; built "$B" FAKE_PRESERVE=development; publish
stopped "a preserve that would take the development form" "preserve's form"; unsigned "no form of preserve: nothing is signed"
signable; built "$B" FAKE_AGENT=preserveargs; publish
stopped "preserve serve's agent with one more argument" "the one argument serve"; unsigned "another agent of preserve: nothing is signed"
# a_signed_package_carries_only_the_operators_own_team_and_holder_profile: the values of an archive come from the dry run's
# runner account, so sign-mac.sh holds them against the operator's own before it signs. The next two cases (another profile in
# the bundle, entitlements that name another team) and, below, a profile of another team and an expired one: nothing is signed.
signable; built "$B" FAKE_HOLDER_PROFILE=other; publish
stopped "a bundle with another profile than the file given" "is not the file $HP"; unsigned "another profile in the bundle: nothing is signed"
signable; built "$B" FAKE_ENTITLEMENTS=otherteam; publish
stopped "entitlements that name another team than the operator's" "are not the release's three (com.apple.application-identifier and keychain-access-groups $TEAM."; unsigned "another team in the entitlements: nothing is signed"
signable; built "$B" FAKE_ENTITLEMENTS=extra; publish
stopped "entitlements with one more than the release's three" "are not the release's three"; unsigned "one more entitlement: nothing is signed"
signable; built "$B" FAKE_AGENT=other; publish
stopped "a property list that names another program" "does not name the label"; unsigned "another program in a property list: nothing is signed"
signable; built "$B" FAKE_AGENT=serveother; publish
stopped "the property list of pledge serve that names another program" "the property list of $SERVE_ID"; unsigned "another program in pledge serve's property list: nothing is signed"
signable; built "$B" FAKE_AGENT=serveargs; publish
stopped "the property list of pledge serve that gives it one more argument" "the one argument serve"; unsigned "another argument in pledge serve's property list: nothing is signed"
signable; built "$B" FAKE_AGENT=servemach; publish
stopped "the property list of pledge serve that names another Mach service" "exactly the two Mach services"; unsigned "another Mach service in pledge serve's property list: nothing is signed"
signable; BUILT_WITH=$T/other-team.provisionprofile; built "$B"; BUILT_WITH=''; PROFILE_FILE=$T/other-team.provisionprofile; publish; PROFILE_FILE=''
stopped "a profile of another team" "is of the team \"OTHER12345\""; unsigned "another team's profile: nothing is signed"
signable; BUILT_WITH=$T/expired.provisionprofile; built "$B"; BUILT_WITH=''; PROFILE_FILE=$T/expired.provisionprofile; publish; PROFILE_FILE=''
stopped "a profile that has expired" "has expired"; unsigned "an expired profile: nothing is signed"
signable; publish FAKE_FAIL=cms; stopped "a profile security cannot read" "cannot read"
signable; publish FAKE_SIGNED_ENT=extra
stopped "a signed bundle that carries one more entitlement than was meant" "the signed pledge-key-holder: its entitlements are not the release's three"
hasnot "a signed bundle with one more entitlement: no package is made" "$S/calls" "pkgbuild "

signable; publish FAKE_SIGNED_ENT=app
stopped "a signed app that carries an entitlement" "the signed pledge.app carries entitlements"
hasnot "a signed app with an entitlement: no package is made" "$S/calls" "pkgbuild "
signable; built "$B" FAKE_APP=otherid; publish
stopped "an app under another identifier" "does not name the identifier de.c-it-work.procession.pledge.app"; unsigned "another identifier of the app: nothing is signed"
signable; publish FAKE_SIGNED_ENT=preserveapp
stopped "preserve's signed app that carries an entitlement" "the signed preserve.app carries entitlements"
hasnot "preserve's app with an entitlement: no package is made" "$S/calls" "pkgbuild "
signable; built "$B" FAKE_APP=otherid-preserve; publish
stopped "preserve's app under another identifier" "does not name the identifier de.c-it-work.procession.preserve.app"; unsigned "another identifier of preserve's app: nothing is signed"
signable; built "$B" FAKE_APP=more; publish
stopped "an app's bundle that holds more than its list, its program and its icon" "holds something else"; unsigned "more in the bundle: nothing is signed"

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
codesign-entitlements|codesign cannot show the entitlements of pledge-key-holder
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

# -- no value typed (mac-values.sh) ------------------------------------------------------------------------------------------
echo "== no value typed: the tag, the repository and the operator's values are found, asked for once, and kept"
g remote add origin "https://someone:s3cret-token@github.com/$REPO.git"
g checkout -q --detach "$TAG" || { echo "STOP: cannot check the tag out: nothing more is run"; exit 2; }
# one_team: the keychain's Developer ID Application identities are of one team. kept_profile: the key holder's profile is
# where doc/mvp-install.md keeps it. values: the file of the operator's values in this run's home.
one_team() { grep -v 'Developer ID Application: Example Works (OTHER12345)' "$T/state/identities-codesigning" > "$S/identities-codesigning"; }
kept_profile() { KP=$H/procession-archives/profiles/pledge-holder-release.provisionprofile; mkdir -p "${KP%/*}"; cp "$HP" "$KP"; }
values() { V=$H/procession-archives/mac-release.values; }
lines() { grep -v '^#' "$V" 2> /dev/null | tr '\n' ';'; }

fresh; values; one_team; kept_profile; run sh "$MAKE"
same "build-mac.sh with no argument: exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
has "the tag on the checked-out commit, the remote's repository" "$S/calls" "gh [release] [view] [$TAG] [--repo] [$REPO]"
has "the team of the keychain's identity and the profile where it is kept" "$S/calls" \
  "package.sh [--offline] [--release] [$TAG] [--team] [$TEAM] [--holder-profile] [$KP]"
hasnot "nothing is asked" "$SCREEN" "then return"
hasnot "the token in the remote's URL is not printed" "$SCREEN" "s3cret-token"
same "the two are written down, and no notary profile, which a build does not need" "$(lines)" "team=$TEAM;holder_profile=$KP;"
same "the file is the account's only" "$(stat -f %Lp "$V")" 600
printf '%s\n' "$PROFILE" > "$T/answers"
TYPED=$T/answers; run sh "$COPY"; TYPED=''
same "sign-mac.sh with no argument, the notary profile's name typed: exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
same "one question" "$(grep -o 'then return: ' "$SCREEN" | wc -l | tr -d ' ')" 1
has "the notary is given the name typed" "$S/calls" "[--keychain-profile] [$PROFILE]"
same "and it is written down beside the others" "$(lines)" "team=$TEAM;holder_profile=$KP;notary_profile=$PROFILE;"
hasnot "the name is not printed" "$SCREEN" "$PROFILE"
run sh "$COPY"
same "a second run does not start" "$RC" 2
MOVE=$(sed -n 's/^STOP: .*then start again: //p' "$SCREEN")
check "and gives the command that moves the first one's directory away" sh -c "$MOVE"
TYPED=/dev/null; run sh "$COPY"; TYPED=''
same "after it, a run asks nothing and passes" "$RC $(grep -c 'then return' "$SCREEN")" "0 0"

fresh; values; mkdir -p "${V%/*}"; printf 'team=WRONG00000\nholder_profile=/nowhere\n' > "$V"; chmod 600 "$V"
run sh "$MAKE" --team "$TEAM" --holder-profile "$HP"
same "a value on the command line wins over the file" "$RC" 0
has "it is the one package.sh gets" "$S/calls" "[--team] [$TEAM] [--holder-profile] [$HP]"
same "and the file stays as it was" "$(lines)" "team=WRONG00000;holder_profile=/nowhere;"
fresh; values; mkdir -p "${V%/*}"; echo "team=$TEAM" > "$V"; chmod 644 "$V"; run sh "$MAKE"
refused "a values file that others can read" "chmod 600"

fresh; values; kept_profile; echo 2 > "$T/answers"
TYPED=$T/answers; run sh "$MAKE"; TYPED=''
same "two teams in the keychain: one is chosen by its number" "$RC $(lines)" "0 team=$TEAM;holder_profile=$KP;"
fresh; values; one_team; mkdir "$T/$N/a dir"; cp "$HP" "$T/$N/a dir/holder.provisionprofile"
printf '%s\n' "$T/$N/a\\ dir/holder.provisionprofile " > "$T/answers"
TYPED=$T/answers; run sh "$MAKE"; TYPED=''
same "no profile where it is kept: the file dragged into Terminal is taken" "$RC $(lines)" \
  "0 team=$TEAM;holder_profile=$T/$N/a dir/holder.provisionprofile;"
fresh; values; one_team; echo holder.provisionprofile > "$T/answers"
TYPED=$T/answers; run sh "$MAKE"; TYPED=''
same "an answer that is no absolute path stops, and is not written down" "$RC $(lines)" "2 team=$TEAM;"
fresh; values; one_team; TYPED=/dev/null; run sh "$MAKE"; TYPED=''
same "no answer stops" "$RC $(grep -c '^STOP: no answer to' "$SCREEN")" "2 1"
unbuilt "no answer: nothing is built"

echo "== no value typed: the tag and the repository are never guessed"
g tag "$TAG-b" "$TAG" && fresh && run sh "$MAKE"
refused "two release tags on the commit" "more than one tag release-*"
has "each is named with its command" "$SCREEN" "build-mac.sh $TAG-b"
g tag -d "$TAG-b" > /dev/null
g checkout -q agent/test; fresh; run sh "$MAKE"
refused "no release tag on the commit" "no tag release-* is on the checked-out commit"
has "the checkout's release tags are named" "$SCREEN" "$TAG"
g checkout -q --detach "$TAG"
g remote add other git@github.com:another/things.git; fresh; run sh "$MAKE"
refused "remotes of two repositories on GitHub" "more than one repository on GitHub"
hasnot "and no URL is printed" "$SCREEN" "s3cret-token"
g remote remove other
for url in "git@github.com:$REPO.git" "ssh://git@github.com/$REPO" "https://github.com/$REPO"; do
  g remote set-url origin "$url"
  # A work directory that is not empty ends the run right after the values.
  fresh; mkdir -p "$M"; echo old > "$M/old"
  run sh "$MAKE" --team "$TEAM" --holder-profile "$HP"
  has "a remote $url" "$SCREEN" "repository $REPO: the checkout's remote on GitHub"
done
g checkout -q agent/test
g remote remove origin

echo
if [ "$FAILED" = 0 ]; then echo "ALL PASSED ($COUNT checks). None of them ran a tool of Apple's, gh, cargo or the real package.sh."; else echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; fi
