#!/bin/sh
# Builds the Mac archive of a release (pledge, pact, preserve, unsigned) from the release's tag. Run on the operator's Mac,
# in their own account, by hand, once per release: GitHub builds the Linux archive only. What the operator does around it:
# doc/mvp-install.md, section 2.
#   sh ci/package/build-mac.sh [--publish]                     from the root of the checkout on the release's tag
# It takes no value: it finds the tag, the repository and the operator's own values itself (mac-values.sh, which says where
# from, and where it writes what it found or asked for). TAG, --repo, --team and --holder-profile give one instead.
# In this order; whatever fails is a STOP, with a line NOT DONE, and nothing is published after one:
#   1. the work directory ~/procession-archives/TAG/mac-build, new or empty, and a temporary directory /tmp/pb.XXXXXX of this
#      run's own; nothing outside the two is written by this script, but the file of the operator's values (mac-values.sh)
#   2. the tag: TAG in the checkout this script lies in, the same commit on GitHub, and the published release TAG with the
#      Linux archive and wheel of that commit
#   3. Xcode answers xcodebuild -version, and its swift answers (the apps are built with it)
#   4. a clone of the tag in src: at the tag's commit, no file changed. Nothing is built in the checkout
#   5. in the clone: the Rust of ci/linux/run.sh, cargo fetch --locked, the workspace tests. A red test is reported (the
#      failing tests and the log, under a head line that says it does not stop the build: the operator's decision of
#      2026-12-16) and the build goes on; only tests that do not compile stop it. Where release.sh ran the Mac's tests for
#      this commit on this Mac and went on past them, which its record ~/procession-archives/before-tag/<commit>-tests says,
#      the workspace tests are not run a second time: they were among those, from the same commit; the red ones the record
#      names are shown again
#   6. in the clone: ci/package/package.sh --offline --release TAG --team TEAMID --holder-profile PATH, into out (the archive then
#      also holds the key holder with that profile in it, the dialog program, the launch agents' property lists and the apps of pledge and preserve,
#      unsigned; the first compile of the app's views is this one, and a failure shows the compiler's errors); then
#      ci/package/wheel.sh, into wheel, with
#      its maturin from PyPI by digest
#   7. what came out: the one archive, both digests, BUILD-INFO's commit and release, what the built pledge says it is,
#      the one wheel of that commit and its digest
#   8. the digests, and the line for a site that pins the unsigned archive
#   9. only with --publish: the release mac-unsigned-TAG with the archive, the wheel and a SHA256SUMS of their two lines
# ci/package/sign-mac.sh takes the archive from out. The archive has no attestation: it is the operator's own build.
#
# --compile-only COMMIT is for ci/package/release.sh, before a tag exists: whether this Mac's compiler takes what the
# steps 5 and 6 build. TAG is then the name the release will have. The same steps, but: step 2 is left out (nothing is asked
# of GitHub); the work directory is ~/procession-archives/TAG/mac-compile, and what an earlier such run left there is removed; the
# clone is of COMMIT, and TAG is set in the clone only, which pushes nothing; step 5 builds the test programs and runs
# none (cargo test --no-run); it ends after step 6, publishes nothing and removes the clone and what step 6 made, so that
# only the logs stay. Its build tree is ~/procession-archives/TAG/target, which stays: a later run for TAG builds there too
# (it says so), and does not compile the dependencies a second time.
# The release is not TAG-mac-unsigned: a tag release-* would start .github/workflows/release.yml.
#
# --dry-run COMMIT is for ci/package/mac-dry-run.sh, the Mac half of the dry run, before a tag exists: the archive and the
# wheel of COMMIT as the release TAG, built once, which the promotion (ci/package/release.sh) signs and publishes as they are.
# As --compile-only (no step 2, nothing asked of GitHub, gh need not be there, the clone is of COMMIT with TAG set in the clone
# only, the build tree is ~/procession-archives/TAG/target), but: the workspace tests are not run here (mac-dry-run.sh runs
# the Mac's tests first), the work directory is ~/procession-archives/TAG/mac-dry-run and stays with out (the archive) and
# wheel, and steps 6, 7 and 8 run as they do for a tag: the archive is checked, BUILD-INFO names COMMIT and "release: TAG",
# the built pledge says TAG. Nothing is published.
# Xcode: DEVELOPER_DIR of the environment if it is set; else /Applications/Xcode.app/Contents/Developer if it is there, given
# to the build only. xcode-select -s is never run. cargo keeps its own caches; the build's target directory is in the clone,
# or ~/procession-archives/TAG/target where --compile-only left one.
# The temporary directory (mode 0700) is the TMPDIR of the builds and the tests, which get nothing on standard input: tests
# bind Unix sockets under TMPDIR, and the one of a person's session on a Mac is too long for that. It is removed when the
# run ends, at a STOP too. A run that stops before step 4 takes its work directory away again: the next start finds none.
# --skip-test NAME leaves the test of that full name out of the workspace tests (cargo test ... -- --exact --skip NAME). It
# is for a test that cannot run on this Mac and that the Linux job of the release ran, and it is the operator's choice for
# this run: the run says "left out by --skip-test: NAME" at step 5, again before its last lines, and in log/left-out.
#
# Exit code: 0 done; 1 a step failed; 2 it could not start. 1 and 2 with a STOP line and a NOT DONE line.
set -u
umask 022
# The build keeps the locale this was started with; what this script itself reads of a tool's output is in C.
unset BUILD_LC_ALL
if [ "${LC_ALL+set}" = set ]; then BUILD_LC_ALL=$LC_ALL; fi
LC_ALL=C
export LC_ALL

PROGRAMS="pledge pact preserve"
# The apps the archive holds (package.sh: MAC_APPS).
APPS="pledge preserve"
WORKFLOW=.github/workflows/release.yml
XCODE_APP=/Applications/Xcode.app/Contents/Developer

RC=2
LEFT="nothing was built or published"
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
# What a run takes away again however it ends: its temporary directory, and its work directory while NEW names it (until
# step 4: nothing is cloned or built yet).
TMP='' NEW=''
tidy() {
  if [ -n "$NEW" ]; then rm -rf "$NEW"; fi
  if [ -n "$TMP" ]; then rm -rf "$TMP" 2> /dev/null || echo "$TMP could not be removed: rm -rf $TMP" >&2; fi
}
trap tidy EXIT

usage() {
  cat <<USAGE
usage: sh ci/package/build-mac.sh [TAG] [--repo OWNER/NAME] [--team TEAMID] [--holder-profile PATH] [--skip-test NAME]... [--publish]
       sh ci/package/build-mac.sh TAG --compile-only COMMIT      (what ci/package/mac-dry-run.sh runs first)
       sh ci/package/build-mac.sh TAG --dry-run COMMIT           (what ci/package/mac-dry-run.sh runs last: the archive, no tag)
Without an option for it, each value is found:
  TAG                the release to build for: the one tag release-* on the checked-out commit. It is pushed, and its
                     release has the Linux archive
  --repo OWNER/NAME  the repository on GitHub that has the release: the one the checkout's remotes name
  --team TEAMID      the team of the Developer ID the release is signed with: from ~/procession-archives/mac-release.values,
                     else the team of the keychain's Developer ID Application identity, else asked
  --holder-profile PATH
                     the Developer ID provisioning profile for the App ID of the key holder (doc/mvp-install.md, section 2),
                     an absolute path: from the same file, else the one kept in ~/procession-archives/profiles, else asked.
                     It goes into the key holder's bundle; sign-mac.sh takes the same file
  --skip-test NAME   leave the test of that full name out of the workspace tests: one that cannot run on this Mac; may be
                     given more than once
  --publish          publish the archive and the wheel as the release mac-unsigned-TAG; without it nothing is published
  --compile-only COMMIT
                     only compile what the build of COMMIT would build as the release TAG; no tag, no release and no
                     archive is needed or made
  --dry-run COMMIT   build the archive and the wheel of COMMIT as the release TAG, without a tag, without the workspace tests
                     and without GitHub; they stay in ~/procession-archives/TAG/mac-dry-run/out and /wheel
  -h, --help         this text
The environment: DEVELOPER_DIR names Xcode's Developer directory, if it is not /Applications/Xcode.app/Contents/Developer.
USAGE
}

# step N WORDS. A --compile-only run is a part of a step of release.sh, which numbers its own.
step() { if [ -z "$COMPILE" ]; then echo "== $1. $2"; else echo "   -- build-mac.sh $1. $2"; fi; }

# ref_of TAG: sets REF_TYPE and REF_SHA to what that tag of the repository points to; both empty if there is no such tag.
ref_of() {
  REF_TYPE='' REF_SHA=''
  "$GH" api --paginate "repos/$REPO/git/matching-refs/tags/$1" --jq '.[] | .ref + " " + .object.type + " " + .object.sha' \
    > "$LOG/ref" 2> "$LOG/ref.err" < /dev/null || stop_with "$LOG/ref.err" "cannot read the tags of $REPO"
  found=$(awk -v ref="refs/tags/$1" '$1 == ref { print $2 " " $3 }' "$LOG/ref")
  REF_TYPE=${found%% *} REF_SHA=${found#* }
}

# name_is_free: a STOP if the repository has a release (a draft too) or a tag of the name mac-unsigned-TAG.
name_is_free() {
  "$GH" api --paginate "repos/$REPO/releases?per_page=100" --jq '.[].tag_name' > "$LOG/releases" 2> "$LOG/releases.err" < /dev/null \
    || stop_with "$LOG/releases.err" "cannot read the releases of $REPO"
  if grep -qxF "$UNSIGNED" "$LOG/releases"; then
    stop "$REPO has a release $UNSIGNED already (a draft counts): nothing is replaced; gh release view $UNSIGNED --repo $REPO"
  fi
  ref_of "$UNSIGNED"
  [ -z "$REF_SHA" ] || stop "$REPO has a tag $UNSIGNED already: nothing is replaced"
}

# left_out: a line for each test that --skip-test names.
left_out() { for t in $SKIP; do echo "left out by --skip-test: $t"; done; }

# tools COMMAND...: COMMAND with the build's tools: cargo's directory after the system's, Xcode's if one was found, this
# run's temporary directory, and the locale this script was started with.
tools() {
  [ -z "$XCODE" ] || set -- DEVELOPER_DIR="$XCODE" "$@"
  set -- TMPDIR="$TMP" "$@"
  if [ "${BUILD_LC_ALL+set}" = set ]; then env PATH="$BUILD_PATH" LC_ALL="$BUILD_LC_ALL" "$@"; else env -u LC_ALL PATH="$BUILD_PATH" "$@"; fi
}

# build NAME COMMAND...: COMMAND in the clone, with the build's tools and nothing on standard input. What it prints goes to
# the screen and to the end of $LOG/NAME. Returns 1 unless its exit code was 0.
build() {
  name=$1; shift
  {
    ( cd "$SRC" && tools "$@" ) 2>&1 < /dev/null
    echo "$?" > "$LOG/$name.rc"
  } | tee -a "$LOG/$name"
  [ "$(cat "$LOG/$name.rc" 2> /dev/null)" = 0 ]
}

# -- arguments ----------------------------------------------------------------------------------------------------------
TAG='' REPO='' TEAM='' HOLDER_PROFILE='' PUBLISH=0 SKIP='' COMPILE='' DRY=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --repo) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--repo needs OWNER/NAME"; REPO=$2; shift 2 ;;
    --skip-test)
      [ "$#" -ge 2 ] || stop "--skip-test needs the full name of a test"
      case "$2" in ''|*[!A-Za-z0-9_:]*) stop "--skip-test takes the full name of a test: letters, digits, _ and : only" ;; esac
      SKIP="$SKIP $2"; shift 2 ;;
    --team) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--team needs a team's id"; TEAM=$2; shift 2 ;;
    --holder-profile) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--holder-profile needs the path of a file"; HOLDER_PROFILE=$2; shift 2 ;;
    --publish) PUBLISH=1; shift ;;
    --compile-only)
      [ "$#" -ge 2 ] || stop "--compile-only needs a commit"
      case "$2" in ''|*[!0-9a-f]*) stop "--compile-only takes a commit's 40 characters" ;; esac
      [ "${#2}" = 40 ] || stop "--compile-only takes a commit's 40 characters"
      COMPILE=$2; shift 2 ;;
    --dry-run)
      [ "$#" -ge 2 ] || stop "--dry-run needs a commit"
      case "$2" in ''|*[!0-9a-f]*) stop "--dry-run takes a commit's 40 characters" ;; esac
      [ "${#2}" = 40 ] || stop "--dry-run takes a commit's 40 characters"
      COMPILE=$2 DRY=1; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "an option this script does not have (sh ci/package/build-mac.sh --help)" ;;
    *) [ -z "$TAG" ] || stop "more than one TAG: one release at a time"; TAG=$1; shift ;;
  esac
done
if [ -n "$COMPILE" ]; then
  [ -n "$TAG" ] || stop "--compile-only and --dry-run need TAG, the name the release will have"
  [ "$PUBLISH" = 0 ] && [ -z "$SKIP" ] || stop "--compile-only and --dry-run go with neither --publish nor --skip-test"
  LEFT="nothing was compiled"
  [ -z "$DRY" ] || LEFT="nothing was built"
fi
# -- preconditions (nothing written yet) -----------------------------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || stop "this is no Mac"
[ "$(uname -m)" = arm64 ] || stop "this Mac is not arm64, and the archive is for arm64"
[ "$(id -u)" != 0 ] || stop "run this in your own account, not as root"
if [ -n "$COMPILE" ]; then GH=''; else GH=$(command -v gh) || stop "gh (the GitHub CLI) is not on the PATH"; fi
CARGO=$(command -v cargo) || stop "cargo is not on the PATH"
RUSTC=$(command -v rustc) || stop "rustc is not on the PATH"
for tool in ${GH:+"$GH"} "$CARGO" "$RUSTC"; do
  case "$tool" in /*:*) stop "$tool lies in a directory with a colon in its name" ;; /*) ;; *) stop "$tool is not a program on the PATH" ;; esac
done
# The system's tools only, never one of the same name from a directory of the account. gh, cargo and rustc were looked up
# before.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
unset GH_HOST GH_REPO GH_DEBUG DEBUG
# Nothing of the account's environment says how or where the build is made.
unset CARGO_BUILD_TARGET RUSTFLAGS CARGO_ENCODED_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER
for tool in git security xcodebuild swift shasum tar tee env dirname awk sed grep cut head tr cat cmp chmod cp mkdir mktemp mv rm ls sort; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
BUILD_PATH=$PATH:${CARGO%/*}
[ "${RUSTC%/*}" = "${CARGO%/*}" ] || BUILD_PATH=$BUILD_PATH:${RUSTC%/*}
case "${HOME:-}" in /*) ;; *) stop "HOME is not set" ;; esac
[ -d "$HOME" ] || stop "HOME is not a directory"
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
[ "$(git -C "$TOP" rev-parse --show-toplevel 2> /dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"
XCODE=${DEVELOPER_DIR:-}
if [ -z "$XCODE" ] && [ -d "$XCODE_APP" ]; then XCODE=$XCODE_APP; fi

# -- the values: given, found or asked for -----------------------------------------------------------------------------------
. "$TOP/ci/package/mac-values.sh" || stop "cannot read $TOP/ci/package/mac-values.sh"
tag_value
repo_value
team_value
holder_profile_value
UNSIGNED=mac-unsigned-$TAG

# -- 1. the work directory ---------------------------------------------------------------------------------------------------
WORK=$HOME/procession-archives/$TAG/mac-build
KEPT_TARGET=$HOME/procession-archives/$TAG/target
step 1 "the work directory"
if [ -n "$COMPILE" ]; then
  WORK=$HOME/procession-archives/$TAG/mac-compile
  [ -z "$DRY" ] || WORK=$HOME/procession-archives/$TAG/mac-dry-run
  # Only --compile-only and --dry-run make a directory of this name, and nothing in it is more than a clone, logs and an archive.
  if [ -d "$WORK" ] && [ ! -L "$WORK" ]; then rm -rf "${WORK:?}" || stop "cannot remove $WORK of an earlier run"; fi
fi
if [ -L "$WORK" ] || [ -e "$WORK" ]; then
  if [ -L "$WORK" ] || [ ! -d "$WORK" ]; then stop "$WORK is not a directory"; fi
  [ -z "$(ls -A "$WORK")" ] || stop "$WORK is not empty (an earlier run?): move it away, then start again: $(away "$WORK")"
else
  mkdir -p "$HOME/procession-archives/$TAG" || stop "cannot make $HOME/procession-archives/$TAG"
  mkdir "$WORK" || stop "cannot make $WORK"
fi
# New or empty: nothing of an earlier run is in it.
NEW=$WORK
RC=1
LOG=$WORK/log
SRC=$WORK/src
OUT=$WORK/out
WHEELS=$WORK/wheel
chmod 0700 "$WORK" || stop "cannot set the mode of $WORK"
mkdir "$LOG" "$WORK/fetched" "$OUT" "$WHEELS" "$WORK/unpacked" || stop "cannot write in $WORK"
CARGO_TARGET_DIR=$SRC/target
if [ -n "$COMPILE" ]; then
  mkdir -p "$KEPT_TARGET" || stop "cannot make $KEPT_TARGET"
  CARGO_TARGET_DIR=$KEPT_TARGET
elif [ -d "$KEPT_TARGET" ] && [ ! -L "$KEPT_TARGET" ]; then
  CARGO_TARGET_DIR=$KEPT_TARGET
  echo "   the build tree that the compile before the tag left: $KEPT_TARGET"
fi
export CARGO_TARGET_DIR
# A short name: the tests bind Unix sockets below it, and a socket's path has about 100 bytes.
TMP=$(mktemp -d /tmp/pb.XXXXXX 2> "$LOG/mktemp") || { TMP=''; stop_with "$LOG/mktemp" "cannot make a temporary directory under /tmp"; }
case "$TMP" in
  /*/pb.??????) ;;
  *) said=$TMP; TMP=''; stop "mktemp named \"$said\", which is no directory /tmp/pb.XXXXXX of this run's own" ;;
esac
if [ -L "$TMP" ] || [ ! -d "$TMP" ]; then said=$TMP; TMP=''; stop "mktemp did not make the directory $said"; fi
chmod 0700 "$TMP" || stop "cannot set the mode of $TMP"
echo "   $WORK"
echo "   $TMP: the TMPDIR of the builds and the tests, removed when this run ends"

# -- 2. the tag --------------------------------------------------------------------------------------------------------------
if [ -n "$COMPILE" ]; then
  COMMIT=$(git -C "$TOP" rev-parse --verify --quiet "$COMPILE^{commit}" 2> /dev/null) || stop "the checkout $TOP has no commit $COMPILE"
  SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
  NAME=procession-$SHORT-arm64-darwin
else
LEFT="the tag and its release are not checked; nothing was built or published"
step 2 "the tag $TAG: here, on GitHub, and its release with the Linux archive and wheel"
[ "$PUBLISH" = 0 ] || name_is_free
COMMIT=$(git -C "$TOP" rev-parse --verify --quiet "refs/tags/$TAG^{commit}" 2> /dev/null) || stop "the checkout $TOP has no tag $TAG"
case "$COMMIT" in *[!0-9a-f]*) COMMIT='' ;; esac
[ "${#COMMIT}" = 40 ] || stop "cannot read the commit of the tag $TAG in $TOP"
ref_of "$TAG"
# An annotated tag points to a tag object, and that one to the commit.
if [ "$REF_TYPE" = tag ]; then
  "$GH" api "repos/$REPO/git/tags/$REF_SHA" --jq '.object.type + " " + .object.sha' > "$LOG/tag" 2> "$LOG/tag.err" < /dev/null \
    || stop_with "$LOG/tag.err" "cannot read the tag $TAG of $REPO"
  found=$(cat "$LOG/tag")
  REF_TYPE=${found%% *} REF_SHA=${found#* }
fi
[ -n "$REF_SHA" ] || stop "$REPO has no tag $TAG: it is pushed first, and its release has the Linux archive (doc/mvp-install.md, section 4)"
if [ "$REF_TYPE" != commit ] || [ "$REF_SHA" != "$COMMIT" ]; then
  stop "the tag $TAG is the commit $COMMIT in $TOP and $REF_TYPE $REF_SHA on GitHub: they are not the same"
fi
SHORT=$(printf '%s\n' "$COMMIT" | cut -c 1-12)
NAME=procession-$SHORT-arm64-darwin
LINUX=procession-$SHORT-x86_64-linux.tar.gz
"$GH" release view "$TAG" --repo "$REPO" --json isDraft,assets --jq '(.isDraft | tostring) + " " + ([.assets[].name] | sort | join(" "))' \
  > "$LOG/release" 2> "$LOG/release.err" < /dev/null \
  || stop_with "$LOG/release.err" "$REPO has no release $TAG: $WORKFLOW has not published the Linux archive"
# The wheel's version is the tag's own, so its name is read, not made: it must be the one wheel of that commit.
LINUX_WHEEL=$(awk -v commit="+g$SHORT-cp312-abi3-manylinux_2_41_x86_64.whl" \
  '{ for (i = 2; i <= NF; i++) if (index($i, "p_ermit-") == 1 && index($i, commit)) print $i }' "$LOG/release")
case "$LINUX_WHEEL" in *[!A-Za-z0-9._+-]*) LINUX_WHEEL='' ;; esac
[ -n "$LINUX_WHEEL" ] && [ "$(cat "$LOG/release")" = "false SHA256SUMS $LINUX_WHEEL $LINUX" ] \
  || stop_with "$LOG/release" "the release $TAG of $REPO is not published with exactly SHA256SUMS, $LINUX and the wheel of that commit"
"$GH" release download "$TAG" --repo "$REPO" --pattern SHA256SUMS --dir "$WORK/fetched" > "$LOG/download-sums" 2>&1 < /dev/null \
  || stop_with "$LOG/download-sums" "cannot fetch SHA256SUMS of the release $TAG"
awk -v want="$LINUX" -v wheel="$LINUX_WHEEL" \
  'length($1) == 64 && $1 !~ /[^0-9a-f]/ { if ($0 == $1 "  " want) a++; if ($0 == $1 "  " wheel) w++ } END { exit !(NR == 2 && a == 1 && w == 1) }' \
  "$WORK/fetched/SHA256SUMS" || stop_with "$WORK/fetched/SHA256SUMS" "SHA256SUMS of the release $TAG is not the two lines of $LINUX and $LINUX_WHEEL"
echo "   commit: $COMMIT"
echo "   release $TAG of $REPO: published, with $LINUX and $LINUX_WHEEL"
fi

# -- 3. Xcode ----------------------------------------------------------------------------------------------------------------
LEFT="nothing was built or published"
step 3 "Xcode"
if ! tools xcodebuild -version > "$LOG/xcode" 2>&1 < /dev/null; then
  sed 's/^/    | /' "$LOG/xcode" >&2
  {
    echo "    package.sh names Xcode in BUILD-INFO and stops without it. Then start again:"
    echo "    - the licence is not agreed to: run it yourself:  sudo ${XCODE:+env DEVELOPER_DIR=$XCODE }xcodebuild -license accept"
    echo "    - Xcode is not at $XCODE_APP: install it, or give its Developer directory as DEVELOPER_DIR"
  } >&2
  stop "Xcode does not answer xcodebuild -version (DEVELOPER_DIR: ${XCODE:-not set, so what xcode-select -p names})"
fi
echo "   $(sed -n 1p "$LOG/xcode"), DEVELOPER_DIR: ${XCODE:-not set}"
# Before the tests, which take long: package.sh builds the apps with this swift.
tools swift --version > "$LOG/swift" 2>&1 < /dev/null \
  || stop_with "$LOG/swift" "swift does not answer --version: the apps are built with it (mac/apps/README.md, what the Mac needs)"
echo "   $(sed -n 1p "$LOG/swift")"

# -- 4. the clone ------------------------------------------------------------------------------------------------------------
LEFT="there is no clone of the tag; nothing was built or published"
if [ -z "$COMPILE" ]; then step 4 "a clone of the tag, from $TOP"; else step 4 "a clone of the commit, from $TOP"; fi
# From here on the work directory stays, with its logs.
NEW=''
if [ -z "$COMPILE" ]; then
  git -c advice.detachedHead=false clone --quiet --no-local --single-branch --branch "$TAG" "$TOP" "$SRC" > "$LOG/clone" 2>&1 < /dev/null \
    || stop_with "$LOG/clone" "git cannot clone the tag $TAG from $TOP"
else
  # The tag is the clone's own: package.sh builds a release only of a commit that has its tag. A tag of that name that the
  # checkout has comes with the clone, and the check below holds it to the commit.
  { git clone --quiet --no-local --no-checkout "$TOP" "$SRC" \
      && git -C "$SRC" -c advice.detachedHead=false checkout --quiet --detach "$COMMIT" \
      && { git -C "$SRC" rev-parse --verify --quiet "refs/tags/$TAG" > /dev/null || git -C "$SRC" -c tag.gpgSign=false tag "$TAG" "$COMMIT"; }
  } > "$LOG/clone" 2>&1 < /dev/null || stop_with "$LOG/clone" "git cannot clone the commit $COMMIT from $TOP"
fi
AT=$(git -C "$SRC" rev-parse --verify --quiet HEAD 2> /dev/null) || stop "the clone has no commit"
[ "$AT" = "$COMMIT" ] || stop "the clone is at $AT, not at the commit of $TAG ($COMMIT)"
AT=$(git -C "$SRC" rev-parse --verify --quiet "refs/tags/$TAG^{commit}" 2> /dev/null) || stop "the clone has no tag $TAG"
[ "$AT" = "$COMMIT" ] || stop "the tag $TAG of the clone is the commit $AT, not $COMMIT"
git -C "$SRC" status --porcelain > "$LOG/status" 2>&1 || stop_with "$LOG/status" "git status failed in the clone"
[ ! -s "$LOG/status" ] || stop_with "$LOG/status" "the clone has files that differ from the commit $COMMIT"
[ -f "$SRC/ci/package/package.sh" ] || stop "the commit of $TAG has no ci/package/package.sh"
[ -f "$SRC/ci/package/wheel.sh" ] || stop "the commit of $TAG has no ci/package/wheel.sh"
echo "   $SRC: at $COMMIT, no file changed"

# -- 5. the tests ------------------------------------------------------------------------------------------------------------
LEFT="the workspace tests did not compile; there is no archive, and nothing was published"
if [ -z "$COMPILE" ]; then
  step 5 "in the clone: cargo fetch --locked, then the workspace tests (they take a while)"
elif [ -n "$DRY" ]; then
  LEFT="the dry run's build did not pass"
  step 5 "in the clone: cargo fetch --locked; no test is run here (ci/package/mac-dry-run.sh ran the Mac's tests)"
else
  LEFT="the compile did not pass"
  step 5 "in the clone: cargo fetch --locked, then the test programs are built, none is run"
fi
RUST=$(sed -n 's/^RUST=//p' "$SRC/ci/linux/run.sh" 2> /dev/null)
case "$RUST" in ''|*[!0-9.]*) stop "ci/linux/run.sh of $TAG names no Rust version as RUST=x.y.z" ;; esac
( cd "$SRC" && tools rustc --version ) > "$LOG/rustc" 2>&1 < /dev/null || stop_with "$LOG/rustc" "rustc does not say its version"
# The Linux archive of the release is built with that Rust.
case "$(cat "$LOG/rustc")" in
  "rustc $RUST "*) ;;
  *) stop_with "$LOG/rustc" "this is not Rust $RUST, which ci/linux/run.sh of $TAG names: rustup toolchain install $RUST --profile minimal, then start again with RUSTUP_TOOLCHAIN=$RUST in the environment" ;;
esac
echo "   $(cat "$LOG/rustc")"
build fetch cargo fetch --locked || stop "cargo fetch --locked failed; what it printed: $LOG/fetch"
# A test program leaves a test out by its full name with --exact --skip NAME: --exact makes a skip the whole name too, and
# without a filter it changes nothing else.
TESTED=$HOME/procession-archives/before-tag/$COMMIT-tests
if [ -z "$COMPILE" ] && [ -f "$TESTED" ] && [ -n "$SKIP" ]; then
  echo "   --skip-test leaves nothing out here: no workspace test is run (below)"
  SKIP=''
fi
set --
if [ -n "$SKIP" ]; then
  left_out | tee "$LOG/left-out" "$LOG/test" || stop "cannot write $LOG/left-out"
  set -- -- --exact
  for t in $SKIP; do set -- "$@" --skip "$t"; done
fi
if [ -z "$COMPILE" ] && [ -f "$TESTED" ]; then
  echo "   the workspace tests are not run again: release.sh ran them for this commit on this Mac and went on, $(head -n 1 "$TESTED") ($TESTED)" \
    | tee -a "$LOG/test"
  if grep -q '^red, reported: ' "$TESTED"; then
    echo "   RED, REPORTED by release.sh, and they do not stop this build:" | tee -a "$LOG/test"
    sed -n 's/^red, reported: /      /p' "$TESTED" | tee -a "$LOG/test"
  fi
elif [ -z "$COMPILE" ]; then
  if ! build test cargo test --workspace --locked --offline --no-fail-fast "$@"; then
    grep -q '^error: could not compile' "$LOG/test" \
      && stop "the test programs of the workspace did not compile; what cargo printed: $LOG/test"
    echo "   RED, REPORTED, and they do not stop this build (the operator's decision of 2026-12-16):"
    grep -e '^test .* \.\.\. FAILED$' "$LOG/test" | sed 's/^test \(.*\) \.\.\. FAILED$/      \1/' | head -n 20
    echo "   what the tests printed: $LOG/test"
  fi
elif [ -n "$DRY" ]; then
  echo "   no workspace test is run by --dry-run" | tee -a "$LOG/test"
else
  build test cargo test --workspace --locked --offline --no-run \
    || stop "the test programs of the workspace did not compile; what cargo printed: $LOG/test"
fi

# -- 6. the archive ----------------------------------------------------------------------------------------------------------
[ -n "$COMPILE" ] || LEFT="there is no archive, and nothing was published"
step 6 "in the clone: package.sh, then wheel.sh"
build package sh ci/package/package.sh --offline --release "$TAG" --team "$TEAM" --holder-profile "$HOLDER_PROFILE" --out "$OUT" \
  || stop "package.sh did not make the archive; what it printed: $LOG/package"
[ -n "$COMPILE" ] || LEFT="there is no wheel; the archive in $OUT is not checked: it is not to be used; nothing was published"
build maturin sh ci/package/wheel.sh --fetch "$SRC/target/maturin" \
  || stop "wheel.sh could not get maturin; what it printed: $LOG/maturin"
# Not into out: sign-mac.sh takes the archive from there, with a SHA256SUMS of its one line.
build wheel sh ci/package/wheel.sh --offline --maturin "$SRC/target/maturin/bin/maturin" --out "$WHEELS" \
  || stop "wheel.sh did not make the wheel; what it printed: $LOG/wheel"

if [ -n "$COMPILE" ] && [ -z "$DRY" ]; then
  rm -rf "${SRC:?}" "${OUT:?}" "${WHEELS:?}" "${WORK:?}/unpacked" "${WORK:?}/fetched" || echo "$WORK holds more than its logs: rm -rf '$WORK'" >&2
  echo "compiled: what the build of $COMMIT as the release $TAG builds. Nothing was tagged, published or kept but the logs in"
  echo "   $LOG and the build tree $KEPT_TARGET"
  exit 0
fi

# -- 7. what came out --------------------------------------------------------------------------------------------------------
LEFT="the archive in $OUT is not checked: it is not to be used; nothing was published"
step 7 "what came out"
ls -A "$OUT" > "$LOG/out" || stop "cannot list $OUT"
[ "$(cat "$LOG/out")" = "SHA256SUMS
$NAME.tar.gz" ] || stop_with "$LOG/out" "$OUT does not hold exactly SHA256SUMS and $NAME.tar.gz, the archive of $COMMIT"
awk -v want="$NAME.tar.gz" 'length($1) == 64 && $1 !~ /[^0-9a-f]/ && $0 == $1 "  " want { good++ } END { exit !(NR == 1 && good == 1) }' \
  "$OUT/SHA256SUMS" || stop_with "$OUT/SHA256SUMS" "SHA256SUMS is not the one line of $NAME.tar.gz"
( cd "$OUT" && shasum -a 256 -c SHA256SUMS ) > "$LOG/digest" 2>&1 || stop_with "$LOG/digest" "$NAME.tar.gz is not the file SHA256SUMS names"
tar -xzf "$OUT/$NAME.tar.gz" -C "$WORK/unpacked" > "$LOG/unpack" 2>&1 || stop_with "$LOG/unpack" "cannot unpack $NAME.tar.gz"
UNPACKED=$WORK/unpacked/$NAME
( cd "$UNPACKED" && shasum -a 256 -c SHA256SUMS ) > "$LOG/digests" 2>&1 \
  || stop_with "$LOG/digests" "the files of $NAME.tar.gz are not the ones its SHA256SUMS names"
for p in $PROGRAMS; do
  if [ -L "$UNPACKED/bin/$p" ] || [ ! -f "$UNPACKED/bin/$p" ]; then stop "$NAME.tar.gz has no program $p"; fi
  grep -q -e "^[0-9a-f]\{64\}  bin/$p\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name bin/$p"
done
grep -qxF "commit: $COMMIT" "$UNPACKED/BUILD-INFO" || stop "BUILD-INFO of $NAME.tar.gz does not name the commit of $TAG ($COMMIT)"
grep -qxF "release: $TAG" "$UNPACKED/BUILD-INFO" || stop "BUILD-INFO of $NAME.tar.gz does not say \"release: $TAG\""
# The pledge of a release has its key holder and dialog built in, and the archive holds both (package.sh).
grep -q '^package form: holder [A-Za-z0-9.-]*, dialog /' "$UNPACKED/BUILD-INFO" || stop "BUILD-INFO of $NAME.tar.gz has no line \"package form: ...\": its pledge has no key holder built in"
for f in libexec/pledge-key-holder.app/Contents/embedded.provisionprofile libexec/pledge-key-holder.entitlements libexec/pledge-dialog; do
  [ ! -L "$UNPACKED/$f" ] && [ -f "$UNPACKED/$f" ] || stop "$NAME.tar.gz has no $f"
  grep -q -e "^[0-9a-f]\{64\}  $f\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name $f"
done
cmp -s "$HOLDER_PROFILE" "$UNPACKED/libexec/pledge-key-holder.app/Contents/embedded.provisionprofile" \
  || stop "the profile in the key holder's bundle is not the file $HOLDER_PROFILE"
for app in $APPS; do
  for f in "apps/$app.app/Contents/Info.plist" "apps/$app.app/Contents/MacOS/$app-app"; do
    [ ! -L "$UNPACKED/$f" ] && [ -f "$UNPACKED/$f" ] || stop "$NAME.tar.gz has no $f"
    grep -q -e "^[0-9a-f]\{64\}  $f\$" "$UNPACKED/SHA256SUMS" || stop "the SHA256SUMS in $NAME.tar.gz does not name $f"
  done
done
SAYS=$("$UNPACKED/bin/pledge" --version 2> "$LOG/version" < /dev/null) || stop_with "$LOG/version" "the built pledge does not say its version"
VERSION=${SAYS#pledge }; VERSION=${VERSION%% *}
# The site's pin compares this tag with the one the pin names (doc/approval-formats.md, section 10).
[ "$SAYS" = "pledge $VERSION (release $TAG, built from $SHORT)" ] \
  || stop "the built pledge says \"$SAYS\", which is not the release $TAG built from $SHORT"
DIGEST=$(shasum -a 256 < "$OUT/$NAME.tar.gz" | cut -d ' ' -f 1)
case "$DIGEST" in *[!0-9a-f]*) DIGEST='' ;; esac
[ "${#DIGEST}" = 64 ] || stop "cannot take the digest of $OUT/$NAME.tar.gz"
grep -q -e "^$DIGEST  " "$OUT/SHA256SUMS" || stop "the digest of $NAME.tar.gz changed while it was checked"
ls -A "$WHEELS" > "$LOG/wheels" || stop "cannot list $WHEELS"
WHEEL=$(sed -n "s/^\(p_ermit-[0-9.]*+g$SHORT-cp312-abi3-macosx_[0-9_]*_arm64\.whl\)\$/\1/p" "$LOG/wheels")
[ -n "$WHEEL" ] && [ "$(cat "$LOG/wheels")" = "SHA256SUMS
$WHEEL" ] || stop_with "$LOG/wheels" "$WHEELS does not hold exactly SHA256SUMS and the arm64 wheel of $COMMIT"
awk -v want="$WHEEL" 'length($1) == 64 && $1 !~ /[^0-9a-f]/ && $0 == $1 "  " want { good++ } END { exit !(NR == 1 && good == 1) }' \
  "$WHEELS/SHA256SUMS" || stop_with "$WHEELS/SHA256SUMS" "SHA256SUMS is not the one line of $WHEEL"
( cd "$WHEELS" && shasum -a 256 -c SHA256SUMS ) > "$LOG/wheel-digest" 2>&1 || stop_with "$LOG/wheel-digest" "$WHEEL is not the file SHA256SUMS names"
WHEEL_DIGEST=$(cut -d ' ' -f 1 "$WHEELS/SHA256SUMS")
echo "   $NAME.tar.gz, both digests checked"
echo "   $WHEEL, its digest checked"
echo "   BUILD-INFO: commit $COMMIT, release $TAG, package form: the key holder and the dialog built in"
echo "   the key holder's bundle holds the profile $HOLDER_PROFILE"
for app in $APPS; do echo "   $app's app: apps/$app.app, unsigned"; done
echo "   $SAYS"

# -- 8. the digest -----------------------------------------------------------------------------------------------------------
step 8 "the unsigned archive of $TAG"
echo "   $OUT/$NAME.tar.gz"
echo "   tag: $TAG"
echo "   sha256:$DIGEST"
echo "   the wheel: $WHEELS/$WHEEL"
echo "   sha256:$WHEEL_DIGEST"
echo "   \"client_release\": {\"tag\": \"$TAG\", \"sha256\": \"sha256:$DIGEST\"}"
echo "   That line is for a site whose persons take this unsigned archive. sign-mac.sh takes the archive from here and prints"
echo "   the line of the signed package."
if [ -n "$DRY" ]; then
  echo "dry run: the archive and the wheel above are for ci/package/mac-dry-run.sh to keep; nothing was tagged or published"
  exit 0
fi
if [ "$PUBLISH" = 0 ]; then
  left_out
  echo "not published: --publish was not given. A run with --publish builds again, and its archive has another digest: pin that one."
  exit 0
fi

# -- 9. the release ----------------------------------------------------------------------------------------------------------
LEFT="nothing was published; the archive of this run is $OUT/$NAME.tar.gz"
step 9 "the release $UNSIGNED"
name_is_free
# The release's assets, under one SHA256SUMS of their two lines.
ASSETS=$WORK/release
mkdir "$ASSETS" && cp "$OUT/$NAME.tar.gz" "$WHEELS/$WHEEL" "$ASSETS/" \
  && cat "$OUT/SHA256SUMS" "$WHEELS/SHA256SUMS" | sort -k 2 > "$ASSETS/SHA256SUMS" || stop "cannot gather the assets in $ASSETS"
( cd "$ASSETS" && shasum -a 256 -c SHA256SUMS ) > "$LOG/assets" 2>&1 || stop_with "$LOG/assets" "the assets are not the files their SHA256SUMS names"
{
  echo "The unsigned archive of the release $TAG for macOS on arm64: pledge, pact and preserve, of the commit"
  echo "$COMMIT, built from the tag on the operator's Mac (ci/package/build-mac.sh), and the wheel of the Python"
  echo "package p_ermit of that commit. The programs and the wheel's module carry the linker's ad-hoc signature only,"
  echo "and neither has an attestation. pledge --version names $TAG."
  echo
  echo "    sha256:$DIGEST  $NAME.tar.gz"
  echo "    sha256:$WHEEL_DIGEST  $WHEEL"
} > "$WORK/notes.md" || stop "cannot write the release's notes"
LEFT="nothing was published; a draft may be left: gh release view $UNSIGNED --repo $REPO, then gh release delete $UNSIGNED --repo $REPO"
( cd "$ASSETS" && "$GH" release create "$UNSIGNED" "$NAME.tar.gz" "$WHEEL" SHA256SUMS --repo "$REPO" --draft --target "$COMMIT" --title "$UNSIGNED" \
  --notes-file "$WORK/notes.md" ) > "$LOG/create" 2>&1 < /dev/null || stop_with "$LOG/create" "the draft of $UNSIGNED was not made whole"
mkdir "$WORK/uploaded" || stop "cannot make $WORK/uploaded"
"$GH" release download "$UNSIGNED" --repo "$REPO" --dir "$WORK/uploaded" > "$LOG/download-back" 2>&1 < /dev/null \
  || stop_with "$LOG/download-back" "cannot fetch back what was uploaded"
ls -A "$WORK/uploaded" > "$LOG/uploaded" || stop "cannot list $WORK/uploaded"
[ "$(cat "$LOG/uploaded")" = "SHA256SUMS
$WHEEL
$NAME.tar.gz" ] || stop_with "$LOG/uploaded" "the draft does not have the three assets of this run"
BACK=$(shasum -a 256 < "$WORK/uploaded/$NAME.tar.gz" | cut -d ' ' -f 1)
[ "$BACK" = "$DIGEST" ] || stop "the archive in the draft has the digest sha256:$BACK, not the one above"
BACK=$(shasum -a 256 < "$WORK/uploaded/$WHEEL" | cut -d ' ' -f 1)
[ "$BACK" = "$WHEEL_DIGEST" ] || stop "the wheel in the draft has the digest sha256:$BACK, not the one above"
cmp -s "$ASSETS/SHA256SUMS" "$WORK/uploaded/SHA256SUMS" || stop "SHA256SUMS in the draft is not the one of this run"
LEFT="whether $UNSIGNED is published is not known: gh release view $UNSIGNED --repo $REPO"
"$GH" release edit "$UNSIGNED" --repo "$REPO" --draft=false > "$LOG/edit" 2>&1 < /dev/null || stop_with "$LOG/edit" "the draft was not published"
"$GH" release view "$UNSIGNED" --repo "$REPO" --json isDraft,url --jq '(.isDraft | tostring) + " " + .url' > "$LOG/view" 2> "$LOG/view.err" < /dev/null \
  || stop_with "$LOG/view.err" "cannot read the release back"
VIEW=$(cat "$LOG/view")
case "$VIEW" in "false https://"*) ;; *) stop_with "$LOG/view" "GitHub does not say that $UNSIGNED is published" ;; esac
left_out
echo "   ${VIEW#false }"
