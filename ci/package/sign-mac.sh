#!/bin/sh
# Signs the Mac programs of a release (pledge, pact, preserve) and makes their signed, notarized package. Run on the
# operator's Mac, in their own account, by hand, once per release, after ci/package/build-mac.sh built the archive there: the
# keychain asks during it, and is answered with Allow, never with Always Allow. Nothing is built here. What the operator
# does around it: doc/mvp-install.md, section 2.
#   sh ci/package/sign-mac.sh [--publish]                      from the root of the checkout on the release's tag
# It takes no value: it finds the tag, the repository and the operator's own values itself (mac-values.sh, which says where
# from, and where it writes what it found or asked for). TAG, --repo, --team, --profile and --holder-profile give one instead.
# In this order; whatever fails is a STOP, with a line NOT DONE, and nothing is published after one:
#   1. the work directory ~/procession-archives/TAG/mac, new or empty; nothing outside it is written by this script, but the
#      file of the operator's values (mac-values.sh)
#   2. the archive of the newest build of TAG, which build-mac.sh left in ~/procession-archives/TAG/mac-build/out, a copy
#      of it: the digest, its own digests, its commit against the one GitHub's tag TAG points to, its release, the package
#      form of its pledge, that its preserve has its engine and the release's form, and the key holder in it: its
#      entitlements are the release's three and its profile is the key holder's profile of this run.
#      It has no attestation: none is asked for
#   3. the one Developer ID Application and the one Developer ID Installer identity of the team; the key holder's profile is
#      the team's and has not expired
#   4. each program signed under its identifier, hardened runtime, timestamp; verified and read back: pledge, pact, preserve,
#      preserve's snapshot helper (identifier de.c-it-work.procession.preserve.helper), the dialog program, the key holder's
#      bundle with its entitlements, whose entitlements and profile are read back, and the apps of pledge and preserve (the
#      bundles, identifiers de.c-it-work.procession.pledge.app and de.c-it-work.procession.preserve.app, with no
#      entitlement at all, which is read back)
#   5. pledge --version of the signed copy names TAG
#   6. the package of them, signed, its signature read back: the programs in /usr/local/bin, the key holder and the dialog
#      program in /usr/local/libexec/pledge, the two apps in /Applications, the snapshot helper in
#      /usr/local/libexec/preserve, the property lists of the
#      holder's two launch agents and of the launch agents of `pledge serve` and `preserve serve` in /Library/LaunchAgents,
#      the helper's launch
#      daemon in /Library/LaunchDaemons, and the scripts that load them at the installation. No bundle of the package is
#      relocatable: the installer puts each where the payload has it, not over a copy of the same identifier elsewhere
#   7. the notary's Accepted, the staple, Gatekeeper's accepted
#   8. the digest, taken after the staple, and the line for the site's pin
#   9. only with --publish: the release mac-TAG with the package and its SHA256SUMS
# The release is not TAG-mac: a tag release-*-mac would start .github/workflows/release.yml.
# --commit COMMIT --archive-digest SHA256 are for ci/package/release.sh, which signs the archive of the dry run before the tag
# is pushed: step 2 then asks nothing of GitHub, takes COMMIT as the commit of the release (BUILD-INFO must name it), and stops,
# before anything is signed, unless the digest of the copy it checks is SHA256, the one the dry run recorded. The two go
# together and not with --publish: release.sh publishes the package this run makes, as it is.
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
# What the package puts where pledge has it built in (crates/p-ledge/src/package_form.rs); ci/package/package.sh has the same lines
# (ci/package/tests/run-tests.sh checks that they agree). The holder's code signing identifier is also its App ID's.
HOLDER_ID=$IDENTIFIERS.pledge.holder
# The launch agent of `pledge serve` and the pledge it runs (ci/package/package.sh has the same lines).
SERVE_ID=$IDENTIFIERS.pledge.serve
PLEDGE_PROGRAM=/usr/local/bin/pledge
BOUND_SERVICE=$IDENTIFIERS.pledge.bound
TARGET_SERVICE=$IDENTIFIERS.pledge.target
DIALOG_ID=$IDENTIFIERS.dialog
LIBEXEC=/usr/local/libexec/pledge
HOLDER_PROGRAM=$LIBEXEC/pledge-key-holder.app/Contents/MacOS/pledge-key-holder
# preserve's snapshot helper (crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md): a launch daemon of the system under
# an identifier of its own, which never changes; ci/package/package.sh has the same lines.
PRESERVE_HELPER_ID=$IDENTIFIERS.preserve.helper
PRESERVE_LIBEXEC=/usr/local/libexec/preserve
PRESERVE_HELPER_PROGRAM=$PRESERVE_LIBEXEC/preserve-helper
# The launch agent of `preserve serve` and the preserve it runs (ci/package/package.sh has the same lines).
PRESERVE_SERVE_ID=$IDENTIFIERS.preserve.serve
PRESERVE_PROGRAM=/usr/local/bin/preserve
# The apps (ci/package/package.sh: MAC_APPS): the bundle apps/<name>.app of the archive, signed under
# de.c-it-work.procession.<name>.app (crates/p-ledge/src/control_rules.rs names the two), installed in /Applications.
APPS="pledge preserve"
APP_MINIMUM_MACOS=13.0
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
usage: sh ci/package/sign-mac.sh [TAG] [--repo OWNER/NAME] [--team TEAMID] [--profile NAME] [--holder-profile PATH] [--publish]
       sh ci/package/sign-mac.sh TAG --commit COMMIT --archive-digest SHA256 [the options above but --publish]
Without an option for it, each value is found:
  TAG                the release to sign: the one tag release-* on the checked-out commit. ci/package/build-mac.sh built
                     its Mac archive on this Mac
  --repo OWNER/NAME  the repository on GitHub that has the release: the one the checkout's remotes name
  --team TEAMID      the team of the two Developer ID identities in the keychain: from
                     ~/procession-archives/mac-release.values, else the team of the Developer ID Application identity,
                     else asked
  --profile NAME     the notary profile in the keychain (made once: xcrun notarytool store-credentials): from the same
                     file, else asked
  --holder-profile PATH
                     the Developer ID provisioning profile for the App ID of the key holder, the file build-mac.sh took
                     (doc/mvp-install.md, section 2), an absolute path: from the same file, else the one kept in
                     ~/procession-archives/profiles, else asked
  --publish          publish the package as the release mac-TAG; without it nothing is published
  --commit COMMIT    the release's commit, 40 characters, where its tag is not pushed yet (ci/package/release.sh)
  --archive-digest SHA256
                     the digest the dry run recorded for the archive, 64 characters; it must be the archive's, else no signing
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

# holder_entitlements FILE: the text plutil -p gives of the one property list the key holder carries: exactly its three
# entitlements, every value built from the team and the holder's identifier (crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md,
# "The bundle and its profile"). Another entitlement, a missing one or another value makes it differ.
holder_entitlements() {
  group=$TEAM.$HOLDER_ID
  plutil -p "$1" > "$LOG/entitlements.shown" 2>&1 || stop_with "$LOG/entitlements.shown" "$2: its entitlements are no property list"
  cat > "$LOG/entitlements.wanted" <<WANTED
{
  "com.apple.application-identifier" => "$group"
  "com.apple.developer.team-identifier" => "$TEAM"
  "keychain-access-groups" => [
    0 => "$group"
  ]
}
WANTED
  cmp -s "$LOG/entitlements.shown" "$LOG/entitlements.wanted" \
    || stop_with "$LOG/entitlements.shown" "$2: its entitlements are not the release's three (com.apple.application-identifier and keychain-access-groups $group, com.apple.developer.team-identifier $TEAM)"
}

# read_back FILE NAME IDENTIFIER: the signature of FILE, read back: it verifies, and its identifier, team, authority, flags and
# timestamp are the ones asked for. NAME is what the STOP lines call it, and the name of its logs.
read_back() {
  file=$1; p=$2; wanted=$3
  codesign --verify --strict --verbose=2 "$file" > "$LOG/verify-$p" 2>&1 \
    || stop_with "$LOG/verify-$p" "the signature of $p does not verify"
  codesign --display --verbose=4 "$file" > "$LOG/display" 2>&1 || stop_with "$LOG/display" "codesign cannot show the signature of $p"
  is=$(field Identifier)
  [ "$is" = "$wanted" ] || stop_with "$LOG/display" "$p is signed under the identifier $is, not $wanted"
  is=$(field TeamIdentifier)
  [ "$is" = "$TEAM" ] || stop_with "$LOG/display" "$p is signed for the team $is, not $TEAM"
  is=$(field Authority)
  [ "$is" = "$APP_NAME" ] || stop_with "$LOG/display" "$p is signed by $is, not by $APP_NAME"
  grep -q '^CodeDirectory .* flags=0x10000(runtime) ' "$LOG/display" \
    || stop_with "$LOG/display" "$p is not signed with the hardened runtime and nothing else"
  is=$(field Timestamp)
  [ -n "$is" ] || stop_with "$LOG/display" "the signature of $p has no trusted timestamp"
  echo "   $p: $wanted, team $TEAM, hardened runtime, timestamp $is"
}

# -- arguments ----------------------------------------------------------------------------------------------------------
TAG='' REPO='' TEAM='' PROFILE='' HOLDER_PROFILE='' PUBLISH=0 GIVEN_COMMIT='' GIVEN_DIGEST=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --repo) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--repo needs OWNER/NAME"; REPO=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--team needs a team's id"; TEAM=$2; shift 2 ;;
    --profile) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--profile needs a name"; PROFILE=$2; shift 2 ;;
    --holder-profile) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--holder-profile needs the path of a file"; HOLDER_PROFILE=$2; shift 2 ;;
    --publish) PUBLISH=1; shift ;;
    --commit)
      [ "$#" -ge 2 ] && [ "${#2}" = 40 ] || stop "--commit takes a commit's 40 characters"
      case "$2" in *[!0-9a-f]*) stop "--commit takes a commit's 40 characters" ;; esac
      GIVEN_COMMIT=$2; shift 2 ;;
    --archive-digest)
      [ "$#" -ge 2 ] && [ "${#2}" = 64 ] || stop "--archive-digest takes a SHA256's 64 characters"
      case "$2" in *[!0-9a-f]*) stop "--archive-digest takes a SHA256's 64 characters" ;; esac
      GIVEN_DIGEST=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "an option this script does not have (sh ci/package/sign-mac.sh --help)" ;;
    *) [ -z "$TAG" ] || stop "more than one TAG: one release at a time"; TAG=$1; shift ;;
  esac
done
[ -n "$GIVEN_COMMIT" ] && [ -n "$GIVEN_DIGEST" ] || [ -z "$GIVEN_COMMIT$GIVEN_DIGEST" ] \
  || stop "--commit and --archive-digest go together: a package signed before the tag is of the bytes the dry run recorded"
[ -z "$GIVEN_COMMIT" ] || [ "$PUBLISH" = 0 ] || stop "--commit does not go with --publish: the tag is not pushed yet, and release.sh publishes the package"
# -- preconditions (nothing written yet) -----------------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this is no Mac"
[ "$(id -u)" != 0 ] || stop "run this in your own account, not as root"
GH=$(command -v gh) || stop "gh (the GitHub CLI) is not on the PATH"
case "$GH" in /*) ;; *) stop "gh is not a program on the PATH" ;; esac
# The system's tools only, never one of the same name from a directory of the account. gh was looked up before.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
for tool in git security codesign pkgbuild pkgutil xcrun spctl shasum plutil tar awk sed grep cut head tr cp cmp chmod mkdir mv rm ls find date dirname sort; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
for tool in notarytool stapler; do
  xcrun --find "$tool" > /dev/null 2>&1 || stop "xcrun finds no $tool: install Xcode or its Command Line Tools"
done
case "${HOME:-}" in /*) ;; *) stop "HOME is not set" ;; esac
[ -d "$HOME" ] || stop "HOME is not a directory"
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
[ "$(git -C "$TOP" rev-parse --show-toplevel 2> /dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"

# -- the values: given, found or asked for -----------------------------------------------------------------------------------
. "$TOP/ci/package/mac-values.sh" || stop "cannot read $TOP/ci/package/mac-values.sh"
# The build-mac.sh command that goes with this run: with the tag and the repository only where they were given here.
BUILD="cd '$TOP' && sh ci/package/build-mac.sh${TAG:+ $TAG}${REPO:+ --repo $REPO}"
tag_value
repo_value
team_value
holder_profile_value
notary_value
MAC=mac-$TAG

# -- 1. the work directory ---------------------------------------------------------------------------------------------------
WORK=$HOME/procession-archives/$TAG/mac
step 1 "the work directory"
if [ -L "$WORK" ] || [ -e "$WORK" ]; then
  if [ -L "$WORK" ] || [ ! -d "$WORK" ]; then stop "$WORK is not a directory"; fi
  [ -z "$(ls -A "$WORK")" ] || stop "$WORK is not empty (an earlier run?): move it away, then start again: $(away "$WORK")"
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
step 2 "the archive of $TAG that build-mac.sh made: checked"
[ "$PUBLISH" = 0 ] || mac_tag_is_free
if [ -n "$GIVEN_COMMIT" ]; then
  COMMIT=$GIVEN_COMMIT
else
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
fi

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
if [ -n "$GIVEN_DIGEST" ]; then
  [ "$(shasum -a 256 < "$WORK/copied/$NAME.tar.gz" | cut -d ' ' -f 1)" = "$GIVEN_DIGEST" ] \
    || stop "the archive $NAME.tar.gz has not the digest sha256:$GIVEN_DIGEST that the dry run recorded: nothing is signed; get the dry run's archive again"
fi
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
# The pledge of a release has its key holder and its dialog program built in, and the archive holds both, unsigned.
grep -qxF "package form: holder $HOLDER_ID, dialog $LIBEXEC/pledge-dialog" "$UNPACKED/BUILD-INFO" \
  || stop "BUILD-INFO of $NAME.tar.gz does not say \"package form: holder $HOLDER_ID, dialog $LIBEXEC/pledge-dialog\": its pledge does not have them built in; build it: $BUILD"
# preserve of a release opens repositories, and never takes the development form
# (doc/adr/a-release-build-never-takes-the-development-form.md).
grep -qxF "binary: preserve (package p-reserve, features: engine-rustic)" "$UNPACKED/BUILD-INFO" \
  || stop "BUILD-INFO of $NAME.tar.gz does not say that preserve has its repository engine; build it: $BUILD"
grep -qxF "preserve's form: release $TAG" "$UNPACKED/BUILD-INFO" \
  || stop "BUILD-INFO of $NAME.tar.gz does not say \"preserve's form: release $TAG\": its preserve would take the development form; build it: $BUILD"
for f in libexec/pledge-key-holder.app/Contents/Info.plist libexec/pledge-key-holder.app/Contents/MacOS/pledge-key-holder \
  libexec/pledge-key-holder.app/Contents/embedded.provisionprofile libexec/pledge-key-holder.entitlements libexec/pledge-dialog \
  libexec/agents/$HOLDER_ID.asking.plist libexec/agents/$HOLDER_ID.automatic.plist libexec/agents/$SERVE_ID.plist \
  package/preinstall package/postinstall package/uninstall.sh; do
  if [ -L "$UNPACKED/$f" ] || [ ! -f "$UNPACKED/$f" ]; then stop "$NAME.tar.gz has no $f: build it: $BUILD"; fi
  grep -q -e "^[0-9a-f]\{64\}  $f\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name $f"
done
# The two things the operator made: the profile in the bundle is the key holder's profile of this run, and the entitlements
# the bundle will carry are the release's.
cmp -s "$HOLDER_PROFILE" "$UNPACKED/libexec/pledge-key-holder.app/Contents/embedded.provisionprofile" \
  || stop "the profile in the key holder's bundle is not the file $HOLDER_PROFILE: build the archive again with that file: $BUILD"
holder_entitlements "$UNPACKED/libexec/pledge-key-holder.entitlements" "the key holder in $NAME.tar.gz"
for role in asking automatic; do
  plist=$UNPACKED/libexec/agents/$HOLDER_ID.$role.plist
  [ "$(plutil -extract Label raw -expect string -o - "$plist" 2> /dev/null)" = "$HOLDER_ID.$role" ] \
    && [ "$(plutil -extract Program raw -expect string -o - "$plist" 2> /dev/null)" = "$HOLDER_PROGRAM" ] \
    && [ "$(plutil -extract ProgramArguments.1 raw -expect string -o - "$plist" 2> /dev/null)" = "$role" ] \
    || stop "the property list of $HOLDER_ID.$role in $NAME.tar.gz does not name the label $HOLDER_ID.$role, the program $HOLDER_PROGRAM and the argument $role"
done
plist=$UNPACKED/libexec/agents/$SERVE_ID.plist
[ "$(plutil -extract Label raw -expect string -o - "$plist" 2> /dev/null)" = "$SERVE_ID" ] \
  && [ "$(plutil -extract Program raw -expect string -o - "$plist" 2> /dev/null)" = "$PLEDGE_PROGRAM" ] \
  && [ "$(plutil -extract ProgramArguments.0 raw -expect string -o - "$plist" 2> /dev/null)" = "$PLEDGE_PROGRAM" ] \
  && [ "$(plutil -extract ProgramArguments.1 raw -expect string -o - "$plist" 2> /dev/null)" = serve ] \
  && [ "$(plutil -extract ProgramArguments.2 raw -o - "$plist" 2> /dev/null)" = '' ] \
  || stop "the property list of $SERVE_ID in $NAME.tar.gz does not name the label $SERVE_ID, the program $PLEDGE_PROGRAM and the one argument serve"
# plutil promises no order of a dictionary's keys.
case "$(plutil -extract MachServices json -o - "$plist" 2> /dev/null)" in
  "{\"$BOUND_SERVICE\":true,\"$TARGET_SERVICE\":true}" | "{\"$TARGET_SERVICE\":true,\"$BOUND_SERVICE\":true}") ;;
  *) stop "the property list of $SERVE_ID in $NAME.tar.gz does not name exactly the two Mach services $BOUND_SERVICE and $TARGET_SERVICE" ;;
esac
# preserve's snapshot helper, its launch daemon's property list and the property list of the launch agent of preserve serve.
for f in bin/preserve-helper libexec/daemons/$PRESERVE_HELPER_ID.plist libexec/agents/$PRESERVE_SERVE_ID.plist; do
  if [ -L "$UNPACKED/$f" ] || [ ! -f "$UNPACKED/$f" ]; then stop "$NAME.tar.gz has no $f: build it: $BUILD"; fi
  grep -q -e "^[0-9a-f]\{64\}  $f\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name $f"
done
daemon=$UNPACKED/libexec/daemons/$PRESERVE_HELPER_ID.plist
[ "$(plutil -extract Label raw -expect string -o - "$daemon" 2> /dev/null)" = "$PRESERVE_HELPER_ID" ] \
  && [ "$(plutil -extract Program raw -expect string -o - "$daemon" 2> /dev/null)" = "$PRESERVE_HELPER_PROGRAM" ] \
  || stop "the property list of $PRESERVE_HELPER_ID in $NAME.tar.gz does not name the label $PRESERVE_HELPER_ID and the program $PRESERVE_HELPER_PROGRAM"
plist=$UNPACKED/libexec/agents/$PRESERVE_SERVE_ID.plist
[ "$(plutil -extract Label raw -expect string -o - "$plist" 2> /dev/null)" = "$PRESERVE_SERVE_ID" ] \
  && [ "$(plutil -extract Program raw -expect string -o - "$plist" 2> /dev/null)" = "$PRESERVE_PROGRAM" ] \
  && [ "$(plutil -extract ProgramArguments.0 raw -expect string -o - "$plist" 2> /dev/null)" = "$PRESERVE_PROGRAM" ] \
  && [ "$(plutil -extract ProgramArguments.1 raw -expect string -o - "$plist" 2> /dev/null)" = serve ] \
  && [ "$(plutil -extract ProgramArguments.2 raw -o - "$plist" 2> /dev/null)" = '' ] \
  || stop "the property list of $PRESERVE_SERVE_ID in $NAME.tar.gz does not name the label $PRESERVE_SERVE_ID, the program $PRESERVE_PROGRAM and the one argument serve"
for app in $APPS; do
  for f in "apps/$app.app/Contents/Info.plist" "apps/$app.app/Contents/MacOS/$app-app" "apps/$app.app/Contents/Resources/$app.icns"; do
    if [ -L "$UNPACKED/$f" ] || [ ! -f "$UNPACKED/$f" ]; then stop "$NAME.tar.gz has no $f: build it: $BUILD"; fi
    grep -q -e "^[0-9a-f]\{64\}  $f\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name $f"
  done
  # Nothing else is in the bundle: what is signed is the property list, the one program and the icon.
  [ "$(cd "$UNPACKED/apps/$app.app" && find . ! -type d | sort | tr '\n' ' ')" = "./Contents/Info.plist ./Contents/MacOS/$app-app ./Contents/Resources/$app.icns " ] \
    || stop "apps/$app.app in $NAME.tar.gz holds something else than its Info.plist, its program and its icon: build it: $BUILD"
  plist=$UNPACKED/apps/$app.app/Contents/Info.plist
  [ "$(plutil -extract CFBundleIdentifier raw -expect string -o - "$plist" 2> /dev/null)" = "$IDENTIFIERS.$app.app" ] \
    && [ "$(plutil -extract CFBundleExecutable raw -expect string -o - "$plist" 2> /dev/null)" = "$app-app" ] \
    && [ "$(plutil -extract LSMinimumSystemVersion raw -expect string -o - "$plist" 2> /dev/null)" = "$APP_MINIMUM_MACOS" ] \
    && [ "$(plutil -extract CFBundleIconFile raw -expect string -o - "$plist" 2> /dev/null)" = "$app" ] \
    || stop "the Info.plist of apps/$app.app in $NAME.tar.gz does not name the identifier $IDENTIFIERS.$app.app, the program $app-app, the icon $app and the minimum system $APP_MINIMUM_MACOS"
done
echo "   commit: $COMMIT"
echo "   archive: $NAME.tar.gz of $BUILT, both digests checked"
if [ -n "$GIVEN_DIGEST" ]; then echo "   BUILD-INFO: that commit, release $TAG; the digest is the one the dry run recorded; no attestation"
else echo "   BUILD-INFO: that commit, release $TAG; built on this Mac, no attestation"; fi
echo "   the key holder: the profile in its bundle is $HOLDER_PROFILE, its entitlements are the release's three"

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
# The key holder's profile is the team's and is good for a while longer: the system kills a holder whose profile it does not accept.
security cms -D -i "$HOLDER_PROFILE" > "$LOG/holder-profile.plist" 2> "$LOG/holder-profile.err" \
  || stop_with "$LOG/holder-profile.err" "security cannot read $HOLDER_PROFILE as a provisioning profile"
is=$(plutil -extract TeamIdentifier.0 raw -expect string -o - "$LOG/holder-profile.plist" 2> /dev/null)
[ "$is" = "$TEAM" ] || stop "the key holder's profile is of the team \"$is\", not $TEAM"
EXPIRES=$(plutil -extract ExpirationDate raw -o - "$LOG/holder-profile.plist" 2> /dev/null)
NOW=$(date -u +%Y-%m-%dT%H:%M:%SZ)
awk -v e="$EXPIRES" -v n="$NOW" 'BEGIN { exit !(e ~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9]Z$/ && e > n) }' \
  || stop "the key holder's profile has expired or says no date (\"$EXPIRES\", now $NOW)"
echo "   the key holder's profile: team $TEAM, good until $EXPIRES"

# -- 4. the programs ---------------------------------------------------------------------------------------------------------
LEFT="the programs are not all signed and checked; there is no package, and nothing was published"
step 4 "signing $PROGRAMS, the snapshot helper, the dialog program, the key holder and the apps of $APPS (codesign asks for the key of the first identity: Allow, never Always Allow)"
for p in $PROGRAMS; do
  file=$WORK/signed/$p
  cp -X "$UNPACKED/bin/$p" "$file" || stop "cannot copy $p"
  chmod 0755 "$file" || stop "cannot set the mode of $p"
  # The hash, not the name: codesign takes a name that another identity's name contains.
  codesign --force --options runtime --timestamp --identifier "$IDENTIFIERS.$p" --sign "$APP_HASH" "$file" \
    > "$LOG/sign-$p" 2>&1 || stop_with "$LOG/sign-$p" "codesign did not sign $p"
  read_back "$file" "$p" "$IDENTIFIERS.$p"
done
# The snapshot helper of preserve, bare, under the identifier its Mach service and its peers know it by.
cp -X "$UNPACKED/bin/preserve-helper" "$WORK/signed/preserve-helper" || stop "cannot copy preserve-helper"
chmod 0755 "$WORK/signed/preserve-helper" || stop "cannot set the mode of preserve-helper"
codesign --force --options runtime --timestamp --identifier "$PRESERVE_HELPER_ID" --sign "$APP_HASH" "$WORK/signed/preserve-helper" \
  > "$LOG/sign-preserve-helper" 2>&1 || stop_with "$LOG/sign-preserve-helper" "codesign did not sign preserve-helper"
read_back "$WORK/signed/preserve-helper" preserve-helper "$PRESERVE_HELPER_ID"
# The dialog program, bare, under an identifier of its own.
cp -X "$UNPACKED/libexec/pledge-dialog" "$WORK/signed/pledge-dialog" || stop "cannot copy pledge-dialog"
chmod 0755 "$WORK/signed/pledge-dialog" || stop "cannot set the mode of pledge-dialog"
codesign --force --options runtime --timestamp --identifier "$DIALOG_ID" --sign "$APP_HASH" "$WORK/signed/pledge-dialog" \
  > "$LOG/sign-pledge-dialog" 2>&1 || stop_with "$LOG/sign-pledge-dialog" "codesign did not sign pledge-dialog"
read_back "$WORK/signed/pledge-dialog" pledge-dialog "$DIALOG_ID"
# The key holder's bundle, signed as a bundle with the entitlements the archive holds and the profile it carries: its
# identifier is the holder's, which is also the App ID's.
cp -R "$UNPACKED/libexec/pledge-key-holder.app" "$WORK/signed/pledge-key-holder.app" || stop "cannot copy the key holder's bundle"
HOLDER=$WORK/signed/pledge-key-holder.app
codesign --force --options runtime --timestamp --identifier "$HOLDER_ID" --entitlements "$UNPACKED/libexec/pledge-key-holder.entitlements" \
  --sign "$APP_HASH" "$HOLDER" > "$LOG/sign-pledge-key-holder" 2>&1 || stop_with "$LOG/sign-pledge-key-holder" "codesign did not sign pledge-key-holder"
read_back "$HOLDER" pledge-key-holder "$HOLDER_ID"
# What the signature carries, not what was meant to go into it.
codesign --display --entitlements :- "$HOLDER" > "$LOG/entitlements.signed" 2> "$LOG/entitlements.err" \
  || stop_with "$LOG/entitlements.err" "codesign cannot show the entitlements of pledge-key-holder"
holder_entitlements "$LOG/entitlements.signed" "the signed pledge-key-holder"
cmp -s "$HOLDER_PROFILE" "$HOLDER/Contents/embedded.provisionprofile" \
  || stop "the signed pledge-key-holder does not carry the profile $HOLDER_PROFILE"
echo "   pledge-key-holder: the release's three entitlements, the profile $HOLDER_PROFILE embedded"
# The apps' bundles, signed as bundles with no entitlement: control.sock lets in only a program of the team under the app's
# identifier with the hardened runtime and nothing that lets code in (crates/p-ledge/src/control_rules.rs).
for app in $APPS; do
  bundle=$WORK/signed/$app.app
  cp -R "$UNPACKED/apps/$app.app" "$bundle" || stop "cannot copy the bundle of $app's app"
  codesign --force --options runtime --timestamp --identifier "$IDENTIFIERS.$app.app" --sign "$APP_HASH" "$bundle" \
    > "$LOG/sign-$app-app" 2>&1 || stop_with "$LOG/sign-$app-app" "codesign did not sign $app.app"
  read_back "$bundle" "$app.app" "$IDENTIFIERS.$app.app"
  codesign --display --entitlements :- "$bundle" > "$LOG/entitlements.$app-app" 2> "$LOG/entitlements.err" \
    || stop_with "$LOG/entitlements.err" "codesign cannot show the entitlements of $app.app"
  [ ! -s "$LOG/entitlements.$app-app" ] || stop_with "$LOG/entitlements.$app-app" "the signed $app.app carries entitlements, and an app has none"
  echo "   $app.app: no entitlement"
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
PAYLOAD_LIBEXEC=$WORK/payload$LIBEXEC
PAYLOAD_PRESERVE=$WORK/payload$PRESERVE_LIBEXEC
AGENTS=$WORK/payload/Library/LaunchAgents
DAEMONS=$WORK/payload/Library/LaunchDaemons
APPLICATIONS=$WORK/payload/Applications
mkdir "$WORK/payload" "$WORK/payload/usr" "$WORK/payload/usr/local" "$BIN" "$WORK/payload/usr/local/libexec" "$PAYLOAD_LIBEXEC" \
  "$PAYLOAD_PRESERVE" "$WORK/payload/Library" "$AGENTS" "$DAEMONS" "$APPLICATIONS" "$WORK/scripts" || stop "cannot make the payload"
for app in $APPS; do
  cp -R "$WORK/signed/$app.app" "$APPLICATIONS/$app.app" || stop "cannot copy the signed $app.app"
done
for p in $PROGRAMS; do
  cp -X "$WORK/signed/$p" "$BIN/$p" || stop "cannot copy the signed $p"
  chmod 0755 "$BIN/$p" || stop "cannot set the mode of the signed $p"
done
# The key holder and the dialog program where pledge has them built in, the property lists where launchd looks, and the
# scripts that load the four services (the holder's two, pledge serve and preserve serve) at the installation and take the
# package away.
cp -X "$WORK/signed/pledge-dialog" "$PAYLOAD_LIBEXEC/pledge-dialog" || stop "cannot copy the signed pledge-dialog"
cp -R "$WORK/signed/pledge-key-holder.app" "$PAYLOAD_LIBEXEC/pledge-key-holder.app" || stop "cannot copy the signed key holder"
cp -X "$UNPACKED/package/uninstall.sh" "$PAYLOAD_LIBEXEC/uninstall.sh" || stop "cannot copy uninstall.sh"
cp -X "$UNPACKED/libexec/agents/$SERVE_ID.plist" "$AGENTS/$SERVE_ID.plist" || stop "cannot copy the property list of pledge serve"
chmod 0644 "$AGENTS/$SERVE_ID.plist" || stop "cannot set the mode of the property list of pledge serve"
cp -X "$UNPACKED/libexec/agents/$PRESERVE_SERVE_ID.plist" "$AGENTS/$PRESERVE_SERVE_ID.plist" || stop "cannot copy the property list of preserve serve"
chmod 0644 "$AGENTS/$PRESERVE_SERVE_ID.plist" || stop "cannot set the mode of the property list of preserve serve"
for role in asking automatic; do
  cp -X "$UNPACKED/libexec/agents/$HOLDER_ID.$role.plist" "$AGENTS/$HOLDER_ID.$role.plist" || stop "cannot copy the property list of $role"
  chmod 0644 "$AGENTS/$HOLDER_ID.$role.plist" || stop "cannot set the mode of the property list of $role"
done
# The snapshot helper where its property list names it, and the property list where launchd looks for the system's daemons; the
# installer gives them to root:wheel (--ownership recommended), which launchd demands of a daemon's program and property list.
cp -X "$WORK/signed/preserve-helper" "$PAYLOAD_PRESERVE/preserve-helper" || stop "cannot copy the signed preserve-helper"
chmod 0755 "$PAYLOAD_PRESERVE/preserve-helper" || stop "cannot set the mode of preserve-helper"
cp -X "$UNPACKED/libexec/daemons/$PRESERVE_HELPER_ID.plist" "$DAEMONS/$PRESERVE_HELPER_ID.plist" || stop "cannot copy the property list of the helper"
chmod 0644 "$DAEMONS/$PRESERVE_HELPER_ID.plist" || stop "cannot set the mode of the property list of the helper"
for f in preinstall postinstall; do
  cp -X "$UNPACKED/package/$f" "$WORK/scripts/$f" || stop "cannot copy $f"
  chmod 0755 "$WORK/scripts/$f" || stop "cannot set the mode of $f"
done
chmod 0755 "$PAYLOAD_LIBEXEC/pledge-dialog" "$PAYLOAD_LIBEXEC/uninstall.sh" || stop "cannot set the modes of the libexec files"
# Every directory of the payload: root's to write only (recommended gives them to root:wheel).
find "$WORK/payload" -type d -exec chmod 0755 {} + || stop "cannot set the modes of the payload's directories"
# But /Applications, which a Mac has with 0775: the installation is not to change it.
chmod 0775 "$APPLICATIONS" || stop "cannot set the mode of the payload's Applications"
# pkgbuild lets the installer put a bundle where a bundle of the same identifier already lies, so a copy in a build
# directory would take the installation and the place where launchd and the person look would stay empty. This list says
# no, for every bundle of the payload.
COMPONENTS=$WORK/components.plist
{
  echo '<?xml version="1.0" encoding="UTF-8"?>'
  echo '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">'
  echo '<plist version="1.0">'
  echo '<array>'
  for path in "${LIBEXEC#/}/pledge-key-holder.app" $(for app in $APPS; do echo "Applications/$app.app"; done); do
    echo '<dict>'
    echo "<key>RootRelativeBundlePath</key><string>$path</string>"
    echo '<key>BundleIsRelocatable</key><false/>'
    echo '<key>BundleIsVersionChecked</key><false/>'
    echo '<key>BundleHasStrictIdentifier</key><true/>'
    echo '<key>BundleOverwriteAction</key><string>upgrade</string>'
    echo '</dict>'
  done
  echo '</array>'
  echo '</plist>'
} > "$COMPONENTS" || stop "cannot write $COMPONENTS"
PKG=procession-$TAG-arm64.pkg
FILE=$WORK/release/$PKG
# recommended: root:wheel for what goes into the system. The scripts of the package: preinstall ends an earlier release's
# holder, pledge serve and preserve serve, postinstall loads the four services into the session of the person who is logged in
# (crates/p-ledge/mac/package).
pkgbuild --root "$WORK/payload" --component-plist "$COMPONENTS" --scripts "$WORK/scripts" --identifier "$IDENTIFIERS.pkg" --install-location / --ownership recommended \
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
  [ -n "$SUBMISSION" ] || stop "the notary did not accept the package (exit code $NOTARY_RC, no submission id); the notary profile's name is from $PROFILE_FROM"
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
  echo "The signed and notarized package of the release $TAG for macOS on arm64: pledge, pact, preserve and the apps of pledge and preserve, of the commit"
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
