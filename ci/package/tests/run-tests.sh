#!/bin/sh
# Tests of sign-mac.sh's own flow, on a Mac, against stand-ins for Apple's tools and gh (fake-mac-tools.sh):
#   sh ci/package/tests/run-tests.sh
# What it refuses, in which order it calls what, with which arguments, what it prints, and that nothing is published after a
# STOP. WHAT THIS DOES NOT TEST: anything of Apple or GitHub. The stand-ins do not model them: that codesign, pkgbuild, the
# notary, the stapler, Gatekeeper or gh take these arguments and answer like this is shown by the operator's first run only.
# The script runs as a copy in which the one line that fixes its PATH puts the stand-ins first, so that none of the real tools
# is reached. shasum, plutil, tar, awk, sed and the like are the real ones.
# It writes only under a directory of its own in $TMPDIR, which it removes at the end. Exit code 0 only if every test passed.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/../sign-mac.sh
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

echo "== syntax"
for f in "$SCRIPT" "$HERE/run-tests.sh" "$HERE/fake-mac-tools.sh"; do check "sh -n ${f##*/}" sh -n "$f"; done

BIN=$T/bin
mkdir "$BIN"
for tool in gh security codesign pkgbuild productsign pkgutil xcrun spctl curl; do
  cp "$HERE/fake-mac-tools.sh" "$BIN/$tool"; chmod 0755 "$BIN/$tool"
done
SYSTEM=/usr/bin:/bin:/usr/sbin:/sbin
COPY=$T/sign-mac.sh
sed "s|^PATH=$SYSTEM\$|PATH=$BIN:$SYSTEM|" "$SCRIPT" > "$COPY"
same "the tools come from the system's directories only, and the copy differs in that one line" "$(diff "$SCRIPT" "$COPY" | grep -c '^>')" 1
# Without that line the copy would reach the real tools: nothing further is run.
[ "$FAILED" = 0 ] || { echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; }

TAG=release-2026-11-30
MAC=mac-$TAG
COMMIT=0123456789abcdef0123456789abcdef01234567
OTHER=ffffffffffffffffffffffffffffffffffffffff
NAME=procession-0123456789ab-arm64-darwin
REPO=example/things
TEAM=TEAM123456
APP="Developer ID Application: Example Works ($TEAM)"
INST="Developer ID Installer: Example Works ($TEAM)"
APP_HASH=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
PROFILE="my notary profile"

# archive PLEDGE COMMIT: the release TAG in the state, with a pledge that says PLEDGE and a BUILD-INFO that names COMMIT.
archive() {
  A=$S/repo/releases/$TAG/assets
  mkdir -p "$A" "$S/build/$NAME/bin"
  for p in pledge pact preserve; do
    # shellcheck disable=SC2016
    printf '#!/bin/sh\necho "%s $*" >> "$FAKE_STATE/calls"\necho "%s"\n' "$p" "$1" > "$S/build/$NAME/bin/$p"
    chmod 0755 "$S/build/$NAME/bin/$p"
  done
  printf 'commit: %s\nrelease: %s\n' "$2" "$TAG" > "$S/build/$NAME/BUILD-INFO"
  ( cd "$S/build/$NAME" && shasum -a 256 BUILD-INFO bin/pact bin/pledge bin/preserve > SHA256SUMS )
  pack
}
# pack: the archive of what lies in the build directory, and the release's SHA256SUMS.
pack() {
  ( cd "$S/build" && tar -czf "$A/$NAME.tar.gz" "$NAME" )
  ( cd "$A" && shasum -a 256 "$NAME.tar.gz" > SHA256SUMS && echo "${COMMIT}${COMMIT%????????????????}  procession-0123456789ab-x86_64-linux.tar.gz" >> SHA256SUMS )
}
# A state in which every step can pass.
S=$T/state
mkdir "$S" "$S/repo" "$S/repo/releases"
archive "pledge 0.0.0 (release $TAG, built from 0123456789ab)" "$COMMIT"
# The tag, and one that begins with its name.
printf '%s commit %s\n%s-2 commit %s\n' "$TAG" "$COMMIT" "$TAG" "$OTHER" > "$S/repo/tags"
: > "$S/repo/objects"
echo "$REPO/.github/workflows/release.yml|refs/tags/$TAG|$COMMIT" > "$S/attested"
# The team's is neither the first nor the last; another team's has the same beginning.
cat > "$S/identities-codesigning" <<LIST
  1) BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB "Apple Development: someone@example.org (OTHER12345)"
  2) $APP_HASH "$APP"
  3) CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC "Developer ID Application: Example Works (OTHER12345)"
     3 valid identities found
LIST
sed '/identities found/d' "$S/identities-codesigning" > "$S/identities"
printf '  4) %s "%s"\n     4 valid identities found\n' DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD "$INST" >> "$S/identities"

# fresh: a copy of it and a home, for the runs that follow.
N=0
fresh() {
  N=$((N + 1)); S=$T/$N/state; H=$T/$N/home
  mkdir "$T/$N" "$H"
  cp -R "$T/state" "$S"
  A=$S/repo/releases/$TAG/assets
  W=$H/procession-archives/$TAG/mac
  PKG=$W/release/procession-$TAG-arm64.pkg
}
# run [VARIABLE=VALUE...] COMMAND...: one run; its output in SCREEN, its exit code in RC. The kernel ends a run that loops: no
# file over 1 MiB (macOS's /bin/sh counts -f in KiB), no process over 10 s of CPU. Such a run is a failed case.
run() {
  SCREEN=$T/$N/screen
  # shellcheck disable=SC3045 # -t is not POSIX; the /bin/sh of macOS, where this runs, has it.
  ( ulimit -f 1024 && ulimit -t 10 || exit 99; exec env PATH="$BIN:$SYSTEM" HOME="$H" FAKE_STATE="$S" "$@" ) > "$SCREEN" 2>&1
  RC=$?
  case "$RC" in
    99) echo "STOP: the limits of a run cannot be set: nothing more is run"; exit 2 ;;
    152|153) bad "the script did not end: the kernel stopped it at its limit of CPU or of file size (exit code $RC), in case $N" ;;
  esac
}
# sign: a run with every option but --publish. publish [VARIABLE=VALUE...]: with it.
sign() { run sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE"; }
publish() { run "$@" sh "$COPY" "$TAG" --repo "$REPO" --team "$TEAM" --profile "$PROFILE" --publish; }
# The calls by their names, one per line.
order() {
  sed -E -n -e 's/^(gh|xcrun) \[([^]]*)\] \[([^]]*)\].*/\1 \2 \3/p' -e 's/^(codesign) \[([^]]*)\].*/\1 \2/p' \
    -e 's/^(pkgbuild|pkgutil|spctl|security|productsign|curl)( .*)?$/\1/p' -e '/^pledge /p' "$S/calls" | grep -Ev '^xcrun --find|^gh api'
}
unpublished() { if grep -qE '^gh \[release\] \[(create|edit|upload|delete)' "$S/calls" 2> /dev/null; then bad "$1: $(grep '^gh .release' "$S/calls" | tr '\n' ' ')"; else ok "$1"; fi; }
unsigned() { if grep -qE '^(codesign|pkgbuild|productsign) ' "$S/calls" 2> /dev/null; then bad "$1: $(grep -E '^(codesign|pkgbuild)' "$S/calls" | head -n 1)"; else ok "$1"; fi; }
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

echo "== a run without --publish"
fresh; sign
same "exit code 0" "$RC" 0
[ "$RC" = 0 ] || sed 's/^/    | /' "$SCREEN"
PROGRAM="codesign --force
codesign --verify
codesign --display"
UNTIL_SPCTL="gh release download
gh release download
gh attestation verify
security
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
same "the order of the calls" "$(order)" "$UNTIL_SPCTL"
unpublished "without --publish nothing is published"
for p in pledge pact preserve; do
  has "$p is signed under its own identifier, with the hardened runtime and a timestamp, by the identity's hash" "$S/calls" \
    "codesign [--force] [--options] [runtime] [--timestamp] [--identifier] [de.c-it-work.procession.$p] [--sign] [$APP_HASH] [$W/signed/$p]"
done
has "the attestation is asked for the workflow, the tag and the commit" "$S/calls" \
  "[--repo] [$REPO] [--signer-workflow] [$REPO/.github/workflows/release.yml] [--source-ref] [refs/tags/$TAG] [--source-digest] [$COMMIT] [--signer-digest] [$COMMIT]"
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
has "what pledge says is printed" "$SCREEN" "   pledge 0.0.0 (release $TAG, built from 0123456789ab)"
has "it says that this digest is not the one to pin" "$SCREEN" "pin that one"
same "nothing is written outside the work directory" "$(cd "$H" && find . -mindepth 1 -maxdepth 3 | LC_ALL=C sort | tr '\n' ' ')" \
  "./procession-archives ./procession-archives/$TAG ./procession-archives/$TAG/mac "
same "the work directory is the account's only" "$(stat -f %Lp "$W")" 700
check "the unpacked archive still checks" sh -c "cd '$W/unpacked/$NAME' && shasum -a 256 -c SHA256SUMS"
sign
same "a second run does not start: the directory is the first one's" "$RC $(shasum -a 256 < "$PKG" | cut -d ' ' -f 1)" "2 $DIGEST"

echo "== a run with --publish"
fresh; publish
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

echo "== an annotated tag"
fresh; echo "$TAG tag 1111111111111111111111111111111111111111" > "$S/repo/tags"
echo "object 1111111111111111111111111111111111111111 commit $COMMIT" > "$S/repo/objects"; sign
same "the commit it stands for is the one that counts" "$RC" 0

echo "== what does not start"
start() { run sh "$COPY" "$@"; }
for t in v1 mac-release-1 release- release-a/b 'release-a b' "release-$(printf '%060d' 1)"; do
  fresh; start "$t" --repo "$REPO" --team "$TEAM" --profile p; refused "the tag '$t'" "TAG"
done
fresh; start "$TAG" --team "$TEAM" --profile p; refused "no --repo" "--repo"
fresh; start "$TAG" --repo "$REPO" --profile p; refused "no --team" "--team"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM"; refused "no --profile" "--profile"
fresh; start "$TAG" --repo "$REPO" --team "$TEAM" --profile p --password hunter2
refused "an option for a secret" "does not have"
hasnot "and what was given for it is not printed" "$SCREEN" hunter2
fresh; mkdir -p "$W"; echo old > "$W/old"; sign
refused "a work directory that is not empty" "is not empty"
same "what lies in it is untouched" "$(ls "$W")" old
fresh; mkdir -p "$T/$N/elsewhere" "${W%/mac}"; ln -s "$T/$N/elsewhere" "$W"; sign
refused "a work directory that is a link" "is not a directory"
fresh; mkdir -p "$W"; sign
same "an empty work directory is taken" "$RC" 0

echo "== the release is not what it should be"
fresh; echo "$TAG-2 commit $COMMIT" > "$S/repo/tags"; publish
stopped "no such tag" "has no tag $TAG"; unsigned "no such tag: nothing is signed"
fresh; publish FAKE_FAIL=gh-tags
stopped "the tags cannot be read" "cannot read the tags"
fresh; echo changed >> "$A/$NAME.tar.gz"; publish
stopped "another archive than SHA256SUMS names" "is not the file SHA256SUMS"; unsigned "another archive: nothing is signed"
hasnot "another archive: it is not unpacked" "$S/calls" "attestation"
for a in "$REPO/.github/workflows/other.yml|refs/tags/$TAG|$COMMIT" "$REPO/.github/workflows/release.yml|refs/heads/main|$COMMIT" \
  "$REPO/.github/workflows/release.yml|refs/tags/$TAG|$OTHER" "example/other/.github/workflows/release.yml|refs/tags/$TAG|$COMMIT"; do
  fresh; publish FAKE_ATTESTED="$a"
  stopped "an attestation of $a" "no attestation"; unsigned "an attestation of $a: nothing is signed"
done
fresh; echo other >> "$S/build/$NAME/bin/pledge"; pack; publish
stopped "a program that the archive's own SHA256SUMS does not name" "are not the ones its SHA256SUMS names"
fresh; archive "pledge 0.0.0 (release $TAG, built from 0123456789ab)" "$OTHER"; publish
stopped "a BUILD-INFO of another commit" "BUILD-INFO"; unsigned "a BUILD-INFO of another commit: nothing is signed"

echo "== the identities"
fresh; echo "  4) EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE \"Developer ID Application: Example Works Two ($TEAM)\"" >> "$S/identities-codesigning"; publish
stopped "two Application identities of the team" "has 2 identities"; unsigned "two Application identities: neither is taken"
has "two Application identities: the list is shown" "$SCREEN" "    |   4) EEEE"
fresh; sed -i '' "/$APP_HASH/d" "$S/identities-codesigning"; publish
stopped "no Application identity of the team" "has 0 identities"; unsigned "no Application identity: no other one is taken"
fresh; echo "  5) FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF \"$INST\"" >> "$S/identities"; publish
stopped "two Installer identities of the team" "has 2 identities"; unsigned "two Installer identities: nothing is signed"

echo "== the signatures read back"
for s in "Identifier=de.c-it-work.procession.other" "TeamIdentifier=OTHER12345" "Authority=Developer ID Application: Other ($TEAM)" \
  "flags=0x0(none)" "flags=0x10002(adhoc,runtime)"; do
  fresh; publish FAKE_SIG="$s"; stopped "a program with $s" "pledge is"
done
fresh; publish FAKE_NO_STAMP=sig; stopped "a program without a trusted timestamp" "no trusted timestamp"
fresh; publish FAKE_NO_STAMP=pkg; stopped "a package without a trusted timestamp" "no trusted timestamp"
fresh; publish FAKE_PKG_SIGNER="Developer ID Installer: Other (OTHER12345)"; stopped "a package of another signer" "is not signed by"

echo "== the version"
for v in "release release-2026-11-29, built from 0123456789ab" "no release, built from 0123456789ab" \
  "release $TAG-2, built from 0123456789ab" "release $TAG, built from ba9876543210"; do
  fresh; archive "pledge 0.0.0 ($v)" "$COMMIT"; publish
  stopped "a pledge that says: $v" "which is not the release $TAG"
  hasnot "a pledge that says: $v: no package is made" "$S/calls" "pkgbuild "
done

echo "== the notary and Gatekeeper"
fresh; publish FAKE_NOTARY=Invalid
stopped "Invalid, with exit code 0" "status Invalid"
has "Invalid: the submission is named" "$SCREEN" "submission: 11111111-2222-3333-4444-555555555555"
has "Invalid: what the notary found is shown" "$SCREEN" "stand-in: what the notary found"
hasnot "Invalid: nothing is stapled" "$S/calls" "stapler] [staple"
hasnot "Invalid: no digest is printed" "$SCREEN" "sha256:"
fresh; publish FAKE_SPCTL="Developer ID"; stopped "Gatekeeper's accepted from another source" "Gatekeeper does not say"

echo "== a stop after codesign leaves nothing published"
while IFS='|' read -r f words; do
  fresh; publish FAKE_FAIL="$f"; stopped "$f fails" "$words"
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

echo "== mac-TAG"
fresh; mkdir "$S/repo/releases/$MAC"; publish
stopped "there is a release mac-TAG (a draft too)" "has a release $MAC already"; unsigned "a release mac-TAG: nothing is signed"
fresh; echo "$MAC commit $OTHER" >> "$S/repo/tags"; publish
stopped "there is a tag mac-TAG" "has a tag $MAC already"; unsigned "a tag mac-TAG: nothing is signed"
fresh; echo "$MAC-2 commit $OTHER" >> "$S/repo/tags"; mkdir "$S/repo/releases/$MAC-2"; publish
same "a release and a tag whose names only begin like it are no reason to stop" "$RC" 0
fresh; publish FAKE_FAIL=gh-releases; stopped "the releases cannot be read" "cannot read the releases"
fresh; publish FAKE_LATE_RELEASE="$MAC"; stopped "a release mac-TAG that appears during the run" "has a release $MAC already"
fresh; publish FAKE_FAIL=gh-create
hasnot "the upload fails: nothing is published" "$S/calls" "[release] [edit]"
has "the upload fails: that is what the STOP line says" "$SCREEN" "STOP: the draft of $MAC was not made whole"
has "the upload fails: the draft that may be left is named" "$SCREEN" "NOT DONE: nothing was published; a draft may be left"
fresh; publish FAKE_UPLOAD=changed
same "another package in the draft than the one whose digest was printed: exit code 1" "$RC" 1
hasnot "and it is not published" "$S/calls" "[release] [edit]"
same "and the draft stays a draft" "$(cat "$S/repo/releases/$MAC/draft")" true
fresh; publish FAKE_FAIL=gh-edit
has "the publishing fails: it says that the outcome is not known" "$SCREEN" "NOT DONE: whether $MAC is published is not known"
has "the publishing fails: that is what the STOP line says" "$SCREEN" "STOP: the draft was not published"

echo
if [ "$FAILED" = 0 ]; then echo "ALL PASSED ($COUNT checks). None of them ran a tool of Apple's that signs, or gh."; else echo "SOME CHECKS FAILED (of $COUNT)"; exit 1; fi
