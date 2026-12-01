#!/bin/sh
# Signs the Mac programs of a release (pledge, pact, preserve) and makes their signed, notarized package. Run on the
# operator's Mac, in their own account, by hand, once per release, after ci/package/build-mac.sh built the archive there: the
# keychain asks during it, and is answered with Allow, never with Always Allow. Nothing is built here. What the operator
# does around it: doc/mvp-install.md, section 2.
#   sh ci/package/sign-mac.sh TAG --repo OWNER/NAME --team TEAMID --profile NAME [--publish]
# In this order; whatever fails is a STOP, with a line NOT DONE, and nothing is published after one:
#   1. the work directory ~/procession-archives/TAG/mac, new or empty; nothing outside it is written by this script
#   2. the archive build-mac.sh left in ~/procession-archives/TAG/mac-build/out, a copy of it: the digest, its own digests,
#      its commit against the one GitHub's tag TAG points to, its release. It has no attestation: none is asked for
#   3. the one Developer ID Application and the one Developer ID Installer identity of the team
#   4. each program signed under its identifier, hardened runtime, timestamp; verified and read back
#   5. pledge --version of the signed copy names TAG
#   6. the package of the three, signed, its signature read back
#   7. the notary's Accepted, the staple, Gatekeeper's accepted
#   8. the digest, taken after the staple, and the line for the site's pin
#   9. only with --publish: the release mac-TAG with the package and its SHA256SUMS
# The release is not TAG-mac: a tag release-*-mac would start .github/workflows/release.yml.
# The notary's credential is in the keychain under the profile's name; this script names it and never sees it.
#
# Exit code: 0 done; 1 a step failed; 2 it could not start. 1 and 2 with a STOP line and a NOT DONE line.
set -u
umask 022
LC_ALL=C
export LC_ALL

PROGRAMS="pledge pact preserve"
# Never changed: the keychain trusts pledge by the team and this identifier.
IDENTIFIERS=de.c-it-work.procession
WORKFLOW=.github/workflows/release.yml

RC=2
LEFT="nothing was signed or published"
stop() {
  trap - HUP INT TERM
  echo "STOP: $*" >&2
  echo "NOT DONE: $LEFT" >&2
  exit "$RC"
}
# stop_with FILE WORDS: a STOP after what a tool printed.
stop_with() {
  file=$1; shift
  if [ -s "$file" ]; then sed 's/^/    | /' "$file" >&2; else echo "    | (it printed nothing)" >&2; fi
  stop "$@"
}
trap 'stop "interrupted"' HUP INT TERM

usage() {
  cat <<USAGE
usage: sh ci/package/sign-mac.sh TAG --repo OWNER/NAME --team TEAMID --profile NAME [--publish]
  TAG                the release to sign: a tag release-* whose Mac archive ci/package/build-mac.sh built on this Mac
  --repo OWNER/NAME  the repository on GitHub that has the release
  --team TEAMID      the team of the two Developer ID identities in the keychain
  --profile NAME     the notary profile in the keychain (made once: xcrun notarytool store-credentials NAME)
  --publish          publish the package as the release mac-TAG; without it nothing is published
  -h, --help         this text
USAGE
}

# step N WORDS
step() { echo "== $1. $2"; }

# ref_of TAG: sets REF_TYPE and REF_SHA to what that tag of the repository points to; both empty if there is no such tag.
ref_of() {
  REF_TYPE='' REF_SHA=''
  "$GH" api --paginate "repos/$REPO/git/matching-refs/tags/$1" --jq '.[] | .ref + " " + .object.type + " " + .object.sha' \
    > "$LOG/ref" 2> "$LOG/ref.err" < /dev/null || stop_with "$LOG/ref.err" "cannot read the tags of $REPO"
  found=$(awk -v ref="refs/tags/$1" '$1 == ref { print $2 " " $3 }' "$LOG/ref")
  REF_TYPE=${found%% *} REF_SHA=${found#* }
}

# mac_tag_is_free: a STOP if the repository has a release (a draft too) or a tag of the name mac-TAG.
mac_tag_is_free() {
  "$GH" api --paginate "repos/$REPO/releases?per_page=100" --jq '.[].tag_name' > "$LOG/releases" 2> "$LOG/releases.err" < /dev/null \
    || stop_with "$LOG/releases.err" "cannot read the releases of $REPO"
  if grep -qxF "$MAC" "$LOG/releases"; then
    stop "$REPO has a release $MAC already (a draft counts): nothing is replaced; gh release view $MAC --repo $REPO"
  fi
  ref_of "$MAC"
  [ -z "$REF_SHA" ] || stop "$REPO has a tag $MAC already: nothing is replaced"
}

# identity KIND FILE: sets ID_HASH and ID_NAME to the one identity "KIND: ... (TEAM)" in what security find-identity wrote
# to FILE. Not exactly one is a STOP with that list.
identity() {
  awk -v kind="$1: " -v team=" ($TEAM)" '
    !match($0, /"[^"]*"$/) { next }
    { name = substr($0, RSTART + 1, RLENGTH - 2) }
    index(name, kind) == 1 && length(name) > length(kind team) && substr(name, length(name) - length(team) + 1) == team \
      && length($2) == 40 && $2 ~ /^[0-9A-Fa-f]+$/ { print $2 " " name }' "$2" > "$LOG/identity"
  count=$(grep -c . "$LOG/identity")
  [ "$count" = 1 ] || stop_with "$2" "the keychain has $count identities \"$1: ... ($TEAM)\" and this takes exactly one"
  ID_HASH=$(cut -d ' ' -f 1 "$LOG/identity")
  ID_NAME=$(cut -d ' ' -f 2- "$LOG/identity")
}

# field NAME: what codesign --display (in $LOG/display) says as NAME=...; the first line of the name.
field() { sed -n "s/^$1=//p" "$LOG/display" | head -n 1; }

# json NAME: the string NAME of the notary's answer; empty if it has none.
json() { plutil -extract "$1" raw -expect string -o - "$LOG/notary.json" 2> /dev/null || :; }

# -- arguments ----------------------------------------------------------------------------------------------------------
TAG='' REPO='' TEAM='' PROFILE='' PUBLISH=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --repo) [ "$#" -ge 2 ] || stop "--repo needs OWNER/NAME"; REPO=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] || stop "--team needs a team's id"; TEAM=$2; shift 2 ;;
    --profile) [ "$#" -ge 2 ] || stop "--profile needs a name"; PROFILE=$2; shift 2 ;;
    --publish) PUBLISH=1; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "an option this script does not have (sh ci/package/sign-mac.sh --help)" ;;
    *) [ -z "$TAG" ] || stop "more than one TAG: one release at a time"; TAG=$1; shift ;;
  esac
done
case "$TAG" in
  '') stop "which release? usage: sh ci/package/sign-mac.sh TAG --repo OWNER/NAME --team TEAMID --profile NAME [--publish]" ;;
  *[!A-Za-z0-9._-]*) stop "TAG may hold letters, digits and . _ - only" ;;
  release-?*) ;;
  *) stop "TAG is a tag release-* (what starts $WORKFLOW)" ;;
esac
[ "${#TAG}" -le 64 ] || stop "TAG has more than 64 characters: no site could pin it"
case "$REPO" in
  '') stop "--repo OWNER/NAME is required" ;;
  */*/*|/*|*/|-*|*/-*|*[!A-Za-z0-9._/-]*) stop "--repo takes OWNER/NAME" ;;
  */*) ;;
  *) stop "--repo takes OWNER/NAME" ;;
esac
case "$TEAM" in
  '') stop "--team TEAMID is required" ;;
  *[!A-Za-z0-9]*) stop "--team takes a team's id: letters and digits only" ;;
esac
case "$PROFILE" in
  '') stop "--profile NAME is required" ;;
  -*|*[[:cntrl:]]*) stop "--profile takes the name of a notary profile" ;;
esac
MAC=mac-$TAG

# -- preconditions (nothing written yet) -----------------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this is no Mac"
[ "$(id -u)" != 0 ] || stop "run this in your own account, not as root"
GH=$(command -v gh) || stop "gh (the GitHub CLI) is not on the PATH"
case "$GH" in /*) ;; *) stop "gh is not a program on the PATH" ;; esac
# The system's tools only, never one of the same name from a directory of the account. gh was looked up before.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
for tool in security codesign pkgbuild pkgutil xcrun spctl shasum plutil tar awk sed grep cut head cp cmp chmod mkdir ls; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
for tool in notarytool stapler; do
  xcrun --find "$tool" > /dev/null 2>&1 || stop "xcrun finds no $tool: install Xcode or its Command Line Tools"
done
case "${HOME:-}" in /*) ;; *) stop "HOME is not set" ;; esac
[ -d "$HOME" ] || stop "HOME is not a directory"

# -- 1. the work directory ---------------------------------------------------------------------------------------------------
WORK=$HOME/procession-archives/$TAG/mac
step 1 "the work directory"
if [ -L "$WORK" ] || [ -e "$WORK" ]; then
  if [ -L "$WORK" ] || [ ! -d "$WORK" ]; then stop "$WORK is not a directory"; fi
  [ -z "$(ls -A "$WORK")" ] || stop "$WORK is not empty (an earlier run?): move it away, then start again"
else
  mkdir -p "$HOME/procession-archives/$TAG" || stop "cannot make $HOME/procession-archives/$TAG"
  mkdir "$WORK" || stop "cannot make $WORK"
fi
RC=1
LOG=$WORK/log
chmod 0700 "$WORK" || stop "cannot set the mode of $WORK"
mkdir "$LOG" "$WORK/copied" "$WORK/unpacked" "$WORK/signed" "$WORK/release" || stop "cannot write in $WORK"
echo "   $WORK"

# -- 2. the archive ----------------------------------------------------------------------------------------------------------
LEFT="the archive is not checked; nothing was signed or published"
BUILT=$HOME/procession-archives/$TAG/mac-build/out
BUILD="sh ci/package/build-mac.sh $TAG --repo $REPO"
step 2 "the archive of $TAG that build-mac.sh made: checked"
[ "$PUBLISH" = 0 ] || mac_tag_is_free
ref_of "$TAG"
# An annotated tag points to a tag object, and that one to the commit.
if [ "$REF_TYPE" = tag ]; then
  "$GH" api "repos/$REPO/git/tags/$REF_SHA" --jq '.object.type + " " + .object.sha' > "$LOG/tag" 2> "$LOG/tag.err" < /dev/null \
    || stop_with "$LOG/tag.err" "cannot read the tag $TAG of $REPO"
  found=$(cat "$LOG/tag")
  REF_TYPE=${found%% *} REF_SHA=${found#* }
fi
[ -n "$REF_SHA" ] || stop "$REPO has no tag $TAG"
COMMIT=$REF_SHA
case "$REF_TYPE $COMMIT" in "commit "*[!0-9a-f]*) COMMIT='' ;; "commit "*) ;; *) COMMIT='' ;; esac
[ "${#COMMIT}" = 40 ] || stop "the tag $TAG of $REPO does not point to a commit: $REF_TYPE $REF_SHA"

SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
NAME=procession-$SHORT-arm64-darwin
if [ -L "$BUILT" ] || [ ! -d "$BUILT" ]; then stop "there is no $BUILT: build the archive of $TAG first: $BUILD"; fi
for f in SHA256SUMS "$NAME.tar.gz"; do
  if [ -L "$BUILT/$f" ] || [ ! -f "$BUILT/$f" ]; then
    ls -A "$BUILT" > "$LOG/built" 2>&1
    stop_with "$LOG/built" "$BUILT has no $f: it does not hold the archive of the commit GitHub's tag $TAG points to ($COMMIT); build it: $BUILD"
  fi
  # The copy is what is checked and signed.
  cp -X "$BUILT/$f" "$WORK/copied/$f" || stop "cannot copy $f"
done
awk -v want="$NAME.tar.gz" 'length($1) == 64 && $1 !~ /[^0-9a-f]/ && $0 == $1 "  " want { good++ } END { exit !(NR == 1 && good == 1) }' \
  "$WORK/copied/SHA256SUMS" || stop_with "$WORK/copied/SHA256SUMS" "SHA256SUMS in $BUILT is not the one line of $NAME.tar.gz; build it again: $BUILD"
( cd "$WORK/copied" && shasum -a 256 -c SHA256SUMS ) > "$LOG/digest" 2>&1 \
  || stop_with "$LOG/digest" "$NAME.tar.gz is not the file the SHA256SUMS beside it names; build it again: $BUILD"
tar -xzf "$WORK/copied/$NAME.tar.gz" -C "$WORK/unpacked" > "$LOG/unpack" 2>&1 || stop_with "$LOG/unpack" "cannot unpack $NAME.tar.gz"
UNPACKED=$WORK/unpacked/$NAME
( cd "$UNPACKED" && shasum -a 256 -c SHA256SUMS ) > "$LOG/digests" 2>&1 \
  || stop_with "$LOG/digests" "the files of $NAME.tar.gz are not the ones its SHA256SUMS names"
for p in $PROGRAMS; do
  if [ -L "$UNPACKED/bin/$p" ] || [ ! -f "$UNPACKED/bin/$p" ]; then stop "$NAME.tar.gz has no program $p"; fi
  grep -q -e "^[0-9a-f]\{64\}  bin/$p\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name bin/$p"
done
grep -qxF "commit: $COMMIT" "$UNPACKED/BUILD-INFO" \
  || stop "BUILD-INFO of $NAME.tar.gz does not name the commit GitHub's tag $TAG points to ($COMMIT); build it: $BUILD"
grep -qxF "release: $TAG" "$UNPACKED/BUILD-INFO" \
  || stop "BUILD-INFO of $NAME.tar.gz does not say \"release: $TAG\": build-mac.sh did not make it; build it: $BUILD"
echo "   commit: $COMMIT"
echo "   archive: $NAME.tar.gz of $BUILT, both digests checked"
echo "   BUILD-INFO: that commit, release $TAG; built on this Mac, no attestation"

# -- 3. the identities -------------------------------------------------------------------------------------------------------
LEFT="nothing was signed or published"
step 3 "the identities of the team $TEAM"
security find-identity -v -p codesigning > "$LOG/identities-codesigning" 2>&1 \
  || stop_with "$LOG/identities-codesigning" "security cannot list the identities"
security find-identity -v > "$LOG/identities" 2>&1 || stop_with "$LOG/identities" "security cannot list the identities"
identity "Developer ID Application" "$LOG/identities-codesigning"
APP_HASH=$ID_HASH APP_NAME=$ID_NAME
identity "Developer ID Installer" "$LOG/identities"
PKG_IDENTITY=$ID_NAME
echo "   programs: $APP_NAME"
echo "   package:  $PKG_IDENTITY"

# -- 4. the programs ---------------------------------------------------------------------------------------------------------
LEFT="the programs are not all signed and checked; there is no package, and nothing was published"
step 4 "signing $PROGRAMS (codesign asks for the key of the first identity: Allow, never Always Allow)"
for p in $PROGRAMS; do
  file=$WORK/signed/$p
  cp -X "$UNPACKED/bin/$p" "$file" || stop "cannot copy $p"
  chmod 0755 "$file" || stop "cannot set the mode of $p"
  # The hash, not the name: codesign takes a name that another identity's name contains.
  codesign --force --options runtime --timestamp --identifier "$IDENTIFIERS.$p" --sign "$APP_HASH" "$file" \
    > "$LOG/sign-$p" 2>&1 || stop_with "$LOG/sign-$p" "codesign did not sign $p"
  codesign --verify --strict --verbose=2 "$file" > "$LOG/verify-$p" 2>&1 \
    || stop_with "$LOG/verify-$p" "the signature of $p does not verify"
  codesign --display --verbose=4 "$file" > "$LOG/display" 2>&1 || stop_with "$LOG/display" "codesign cannot show the signature of $p"
  is=$(field Identifier)
  [ "$is" = "$IDENTIFIERS.$p" ] || stop_with "$LOG/display" "$p is signed under the identifier $is, not $IDENTIFIERS.$p"
  is=$(field TeamIdentifier)
  [ "$is" = "$TEAM" ] || stop_with "$LOG/display" "$p is signed for the team $is, not $TEAM"
  is=$(field Authority)
  [ "$is" = "$APP_NAME" ] || stop_with "$LOG/display" "$p is signed by $is, not by $APP_NAME"
  grep -q '^CodeDirectory .* flags=0x10000(runtime) ' "$LOG/display" \
    || stop_with "$LOG/display" "$p is not signed with the hardened runtime and nothing else"
  is=$(field Timestamp)
  [ -n "$is" ] || stop_with "$LOG/display" "the signature of $p has no trusted timestamp"
  echo "   $p: $IDENTIFIERS.$p, team $TEAM, hardened runtime, timestamp $is"
done

# -- 5. the version ----------------------------------------------------------------------------------------------------------
LEFT="there is no package, and nothing was published"
step 5 "what the signed pledge says it is"
SAYS=$("$WORK/signed/pledge" --version 2> "$LOG/version" < /dev/null) || stop_with "$LOG/version" "the signed pledge does not say its version"
VERSION=${SAYS#pledge }; VERSION=${VERSION%% *}
# The site's pin compares this tag with the one the pin names (doc/approval-formats.md, section 10).
[ "$SAYS" = "pledge $VERSION (release $TAG, built from $SHORT)" ] \
  || stop "the signed pledge says \"$SAYS\", which is not the release $TAG built from $SHORT"
echo "   $SAYS"

# -- 6. the package ----------------------------------------------------------------------------------------------------------
LEFT="there is no signed and checked package, and nothing was published"
step 6 "the package (pkgbuild asks for the key of the second identity: Allow, never Always Allow)"
BIN=$WORK/payload/usr/local/bin
mkdir "$WORK/payload" "$WORK/payload/usr" "$WORK/payload/usr/local" "$BIN" || stop "cannot make $BIN"
for p in $PROGRAMS; do
  cp -X "$WORK/signed/$p" "$BIN/$p" || stop "cannot copy the signed $p"
  chmod 0755 "$BIN/$p" || stop "cannot set the mode of the signed $p"
done
chmod 0755 "$WORK/payload" "$WORK/payload/usr" "$WORK/payload/usr/local" "$BIN" || stop "cannot set the modes of the payload"
PKG=procession-$TAG-arm64.pkg
FILE=$WORK/release/$PKG
# recommended: root:wheel for what goes into the system. No --scripts: nothing runs at the installation.
pkgbuild --root "$WORK/payload" --identifier "$IDENTIFIERS.pkg" --install-location / --ownership recommended \
  --sign "$PKG_IDENTITY" --timestamp "$FILE" > "$LOG/pkgbuild" 2>&1 || stop_with "$LOG/pkgbuild" "pkgbuild did not make the package"
pkgutil --check-signature "$FILE" > "$LOG/package" 2>&1 || stop_with "$LOG/package" "the signature of the package does not check"
awk -v want="1. $PKG_IDENTITY" '{ sub(/^ +/, "") } $0 == want { found = 1 } END { exit !found }' "$LOG/package" \
  || stop_with "$LOG/package" "the package is not signed by $PKG_IDENTITY"
STAMP=$(sed -n 's/^ *Signed with a trusted timestamp on: *//p' "$LOG/package")
[ -n "$STAMP" ] || stop_with "$LOG/package" "the signature of the package has no trusted timestamp"
echo "   $PKG: signed by $PKG_IDENTITY, timestamp $STAMP"

# -- 7. the notary -----------------------------------------------------------------------------------------------------------
LEFT="the package is not notarized, stapled and accepted; no digest was printed, and nothing was published"
step 7 "the notary (it takes minutes), the staple, Gatekeeper"
xcrun notarytool submit "$FILE" --keychain-profile "$PROFILE" --wait --output-format json \
  > "$LOG/notary.json" 2> "$LOG/notary.err" < /dev/null
NOTARY_RC=$?
STATUS=$(json status)
SUBMISSION=$(json id)
case "$SUBMISSION" in *[!0-9A-Fa-f-]*|-*) SUBMISSION='' ;; esac
if [ "$NOTARY_RC" != 0 ] || [ "$STATUS" != Accepted ]; then
  sed 's/^/    | /' "$LOG/notary.json" "$LOG/notary.err" >&2
  [ -n "$SUBMISSION" ] || stop "the notary did not accept the package (exit code $NOTARY_RC, no submission id)"
  echo "   submission: $SUBMISSION" >&2
  xcrun notarytool log "$SUBMISSION" --keychain-profile "$PROFILE" > "$LOG/notary-log" 2>&1 < /dev/null || :
  stop_with "$LOG/notary-log" "the notary did not accept the package: status ${STATUS:-none}, exit code $NOTARY_RC"
fi
echo "   submission $SUBMISSION: $STATUS"
xcrun stapler staple "$FILE" > "$LOG/staple" 2>&1 || stop_with "$LOG/staple" "the ticket was not stapled to the package"
xcrun stapler validate "$FILE" > "$LOG/validate" 2>&1 || stop_with "$LOG/validate" "the stapled ticket does not validate"
spctl --assess --type install --verbose "$FILE" > "$LOG/gatekeeper" 2>&1 || stop_with "$LOG/gatekeeper" "Gatekeeper does not accept the package"
if ! grep -q ': accepted$' "$LOG/gatekeeper" || ! grep -qxF "source=Notarized Developer ID" "$LOG/gatekeeper"; then
  stop_with "$LOG/gatekeeper" "Gatekeeper does not say: accepted, source=Notarized Developer ID"
fi
echo "   stapled; Gatekeeper: accepted, source=Notarized Developer ID"

# -- 8. the digest: after the staple, which changes the file ---------------------------------------------------------------------
LEFT="no digest was printed, and nothing was published"
step 8 "the package of $TAG"
DIGEST=$(shasum -a 256 < "$FILE" | cut -d ' ' -f 1)
case "$DIGEST" in *[!0-9a-f]*) DIGEST='' ;; esac
[ "${#DIGEST}" = 64 ] || stop "cannot take the digest of $FILE"
echo "$DIGEST  $PKG" > "$WORK/release/SHA256SUMS" || stop "cannot write SHA256SUMS"
echo "   $FILE"
echo "   tag: $TAG"
echo "   sha256:$DIGEST"
echo "   \"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$DIGEST\"}"
if [ "$PUBLISH" = 0 ]; then
  echo "not published: --publish was not given. A run with --publish makes another package, with another digest: pin that one."
  exit 0
fi

# -- 9. the release ----------------------------------------------------------------------------------------------------------
LEFT="nothing was published; the package of this run is $FILE"
step 9 "the release $MAC"
mac_tag_is_free
{
  echo "The signed and notarized package of the release $TAG for macOS on arm64: pledge, pact and preserve, of the commit"
  echo "$COMMIT. pledge --version names $TAG."
  echo
  echo "    sha256:$DIGEST"
} > "$WORK/release/notes.md" || stop "cannot write the release's notes"
LEFT="nothing was published; a draft may be left: gh release view $MAC --repo $REPO, then gh release delete $MAC --repo $REPO"
( cd "$WORK/release" && "$GH" release create "$MAC" "$PKG" SHA256SUMS --repo "$REPO" --draft --target "$COMMIT" --title "$MAC" \
  --notes-file notes.md ) > "$LOG/create" 2>&1 < /dev/null || stop_with "$LOG/create" "the draft of $MAC was not made whole"
mkdir "$WORK/uploaded" || stop "cannot make $WORK/uploaded"
"$GH" release download "$MAC" --repo "$REPO" --dir "$WORK/uploaded" > "$LOG/download-back" 2>&1 < /dev/null \
  || stop_with "$LOG/download-back" "cannot fetch back what was uploaded"
ls -A "$WORK/uploaded" > "$LOG/uploaded" || stop "cannot list $WORK/uploaded"
[ "$(cat "$LOG/uploaded")" = "SHA256SUMS
$PKG" ] || stop_with "$LOG/uploaded" "the draft does not have the two assets of this run"
BACK=$(shasum -a 256 < "$WORK/uploaded/$PKG" | cut -d ' ' -f 1)
[ "$BACK" = "$DIGEST" ] || stop "the package in the draft has the digest sha256:$BACK, not the one above"
cmp -s "$WORK/release/SHA256SUMS" "$WORK/uploaded/SHA256SUMS" || stop "SHA256SUMS in the draft is not the one of this run"
LEFT="whether $MAC is published is not known: gh release view $MAC --repo $REPO"
"$GH" release edit "$MAC" --repo "$REPO" --draft=false > "$LOG/edit" 2>&1 < /dev/null || stop_with "$LOG/edit" "the draft was not published"
"$GH" release view "$MAC" --repo "$REPO" --json isDraft,url --jq '(.isDraft | tostring) + " " + .url' > "$LOG/view" 2> "$LOG/view.err" < /dev/null \
  || stop_with "$LOG/view.err" "cannot read the release back"
VIEW=$(cat "$LOG/view")
case "$VIEW" in "false https://"*) ;; *) stop_with "$LOG/view" "GitHub does not say that $MAC is published" ;; esac
echo "   ${VIEW#false }"
