#!/bin/sh
# Release binaries of the checkout this script lies in, with their units and example settings, as one archive for the
# system and architecture it runs on, and a file of digests. Run it ON a machine of the target: Linux (Debian 13, or the
# container of ci/linux) or a Mac (darwin). Nothing is cross-built, nothing is uploaded, nothing is signed.
#   sh ci/package/package.sh [OPTIONS] [BINARY...]
# The binaries per system; a name the system does not take is refused:
#   linux   default player page preserve; takes any of ALL_BINS
#   darwin  default pledge pact preserve; takes these three only
# It makes, in the output directory:
#   procession-<commit, 12 characters>-<architecture>-<system>.tar.gz     (system: linux or darwin)
#   SHA256SUMS                      the digest of that archive (a line of another archive in it is kept)
# and in the archive, under one directory of the same name:
#   BUILD-INFO                      the commit, the release if it is one, each binary with its package and features and the settings keys it
#                                   accepts, the toolchain, the machine; on darwin also macOS, Xcode, the SDK, the
#                                   deployment target, and that the binaries carry only the linker's ad-hoc signature
#   SHA256SUMS                      the digests of the files below
#   bin/<binary>                    mode 0755
#   contrib/<crate>/<file>          units and example files, under the crate they lie in, mode 0644
#
# What is the same on every run of one commit: the names, the order and the modes of the entries, their owner (0:0) and
# their time (the commit's). What is not known to be the same: the binaries' bytes (toolchain, C compiler, the path
# of the checkout), and so the digests.
#
# Exit code: 0 the archive is made; 1 the build or the packing failed; 2 it could not start (a STOP line says why).
set -u

ALL_BINS="player page porter pledge pact probe prover p-usher place plumber preserve"
# Linux: what the MVP's guests run, and preserve; any of ALL_BINS may be named instead.
LINUX_DEFAULT="player page preserve"
# darwin: what the person's Mac runs; the default and the only binaries darwin takes.
DARWIN_BINS="pledge pact preserve"
# A feature that must never be in a packaged build.
FORBIDDEN_FEATURES="test-verbs test-support broker-test-support service-tests guard-preserve-order testing engine-tests"

stop() { echo "STOP: $*" >&2; exit 2; }
fail() { echo "FAIL: $*" >&2; exit 1; }

usage() {
  cat <<USAGE
usage: sh ci/package/package.sh [OPTIONS] [BINARY...]
  BINARY        which binaries to package; the default and what is taken depend on the system:
                  linux   default: $LINUX_DEFAULT; one or more of: $ALL_BINS
                  darwin  default: $DARWIN_BINS; these only
  --out DIR     where the archive and SHA256SUMS go (default: target/package in the checkout)
  --release TAG the release this is: a tag of the packaged commit (default: the tag release-* of that commit if it has
                exactly one; none: the binaries say that they are no release)
  --offline     pass --offline to cargo (the crates are fetched already)
  --any-os      run on a system that is neither Linux nor darwin: for trying the script; the Linux sets apply and the
                archive's name says the system
  -h, --help    this text
The checkout must be clean: no tracked file changed, no untracked file. The commit packaged is printed.
On darwin, BUILD-INFO also names macOS, Xcode (xcodebuild -version), the SDK and the deployment target; a tool missing is
a STOP. The darwin binaries carry only the linker's ad-hoc signature: they are signed before use (doc/mvp-install.md).
USAGE
}

# spec BINARY: sets PKG, FEATURES, CONTRIB (paths in the checkout) and KEYS for a binary. Returns 1 for a name that is
# none. KEYS is the subcommand that prints the settings keys the binary accepts, one line per file, or empty.
# The one place that says how a binary is built and what ships beside it.
spec() {
  FEATURES=
  CONTRIB=
  KEYS=
  case "$1" in
    # With the service (`player service`), its example settings, and the example of what the shared service layer fixes.
    player) PKG=p-layer; FEATURES=service; KEYS=keys
      CONTRIB="crates/p-layer/contrib/p-layer.service crates/p-layer/contrib/p-layer-hardening.conf crates/p-layer/contrib/p-layer.toml crates/p-layer/contrib/player.json crates/p-layer/contrib/p-layer-agents.service crates/p-layer/contrib/p-layer-agents-hardening.conf crates/p-layer/contrib/p-layer-agents-setup.service crates/p-layer/contrib/p-layer-agents-setup.timer crates/p-layer/contrib/p-layer-agents-setup-hardening.conf crates/p-act/contrib/service-broker-form.json" ;;
    page) PKG=p-age
      CONTRIB="crates/p-age/contrib/page.service crates/p-age/contrib/page-hardening.conf crates/p-age/contrib/page.json crates/p-age/contrib/site.json crates/p-age/contrib/directory.json" ;;
    porter) PKG=p-orter
      CONTRIB="crates/p-orter/contrib/porter.service crates/p-orter/contrib/porter-setup.service crates/p-orter/contrib/porter-setup.timer crates/p-orter/contrib/porter.json crates/p-orter/contrib/porter.sudoers" ;;
    pledge) PKG=p-ledge
      CONTRIB="crates/p-ledge/contrib/config.json" ;;
    pact) PKG=p-act; FEATURES=pact,pact-tls ;;
    # Without test-verbs: real verbs only.
    probe) PKG=p-robe ;;
    prover) PKG=p-rover ;;
    p-usher) PKG=p-usher
      CONTRIB="crates/p-usher/contrib/p-usher.service crates/p-usher/contrib/p-usher.toml" ;;
    place) PKG=p-lace
      CONTRIB="crates/p-lace/contrib/p-lace.service crates/p-lace/contrib/p-lace-host.service crates/p-lace/contrib/p-lace-sudoers.example" ;;
    plumber) PKG=p-lumber ;;
    # Default features, so without its engine (engine-rustic). Nothing under contrib, no keys.
    preserve) PKG=p-reserve ;;
    *) return 1 ;;
  esac
}

# features_of_line: the features of one compiler-artifact message on standard input, as cargo wrote them.
features_of_line() { sed -n 's/.*"features":\[\([^]]*\)\].*/\1/p'; }

# forbidden_in MESSAGES: prints "package feature" for every artifact of this workspace built with a forbidden feature.
forbidden_in() {
  grep -F '"reason":"compiler-artifact"' "$1" | grep -F '/crates/p-' | while IFS= read -r line; do
    feats=$(printf '%s\n' "$line" | features_of_line)
    for f in $FORBIDDEN_FEATURES; do
      case "$feats" in *"\"$f\""*) echo "$(printf '%s\n' "$line" | sed -n 's/.*"package_id":"\([^"]*\)".*/\1/p') $f" ;; esac
    done
  done
}

# executable_in MESSAGES BINARY: the path cargo names for that binary; never a guessed place.
executable_in() {
  found=$(grep -F '"reason":"compiler-artifact"' "$1" | grep -F '"kind":["bin"]' | grep -F "\"name\":\"$2\"" \
    | sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
  [ "$(printf '%s\n' "$found" | grep -c .)" = 1 ] || return 1
  case "$found" in /*) ;; *) return 1 ;; esac
  printf '%s\n' "$found"
}

# release_of COMMIT TAG: prints the release's tag. TAG if given, which must be a tag of that commit; else the commit's one
# tag release-*; nothing if it has none. A STOP for a tag of another commit, for several, and for one that is not
# [A-Za-z0-9][A-Za-z0-9._-]{0,63} (doc/approval-formats.md, section 10).
release_of() {
  tag=$2
  if [ -n "$tag" ]; then
    at=$(git rev-parse --verify --quiet "refs/tags/$tag^{commit}") || stop "there is no tag $tag"
    [ "$at" = "$1" ] || stop "the tag $tag is of the commit $at, not of $1"
  else
    tag=$(git tag --points-at "$1" --list 'release-*') || stop "git tag failed"
    [ "$(printf '%s\n' "$tag" | grep -c .)" -le 1 ] || stop "the commit $1 has several tags release-*: say which with --release"
  fi
  case "$tag" in
    '') return 0 ;;
    *[!A-Za-z0-9._-]*|[!A-Za-z0-9]*) stop "$tag is not a release's tag: letters, digits and . _ - only, a letter or a digit first" ;;
  esac
  [ "${#tag}" -le 64 ] || stop "$tag is not a release's tag: more than 64 characters"
  printf '%s\n' "$tag"
}

# fact NAME COMMAND...: sets NAME to what COMMAND prints; a STOP if it fails or prints nothing.
fact() {
  name=$1; shift
  out=$("$@") || stop "$* failed: BUILD-INFO names macOS, Xcode, the SDK and the deployment target"
  [ -n "$out" ] || stop "$* printed nothing"
  eval "$name=\$out"
}

# sum256 FILE...: "digest  name" lines, as sha256sum writes them.
sum256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

# -- arguments ----------------------------------------------------------------------------------------------------------
OUT=
OFFLINE=
RELEASE=
ANY_OS=0
BINS=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) [ "$#" -ge 2 ] || stop "--out needs a directory"; OUT=$2; shift 2 ;;
    --offline) OFFLINE=--offline; shift ;;
    --release) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--release needs a tag"; RELEASE=$2; shift 2 ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "unknown option: $1 (sh ci/package/package.sh --help)" ;;
    *) spec "$1" || stop "$1 is not a binary of this workspace; the binaries are: $ALL_BINS"
       case " $BINS " in *" $1 "*) stop "$1 is named twice" ;; esac
       BINS="$BINS $1"; shift ;;
  esac
done

# -- preconditions (nothing changed yet) ----------------------------------------------------------------------------
for tool in git cargo rustc tar gzip sed grep sort find touch chmod cp mkdir uname tr; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed"
done
command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || stop "neither sha256sum nor shasum is installed"
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
cd "$TOP" || stop "cannot enter $TOP"
[ "$(git rev-parse --show-toplevel 2>/dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"
[ -f Cargo.lock ] || stop "$TOP has no Cargo.lock"
SYSTEM=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m)
case "$SYSTEM$ARCH" in *[!a-z0-9_]*) stop "the system or the architecture has a name this script does not take: $SYSTEM $ARCH" ;; esac
case "$SYSTEM" in
  linux) DEFAULT_BINS=$LINUX_DEFAULT; TAKES=$ALL_BINS ;;
  darwin) DEFAULT_BINS=$DARWIN_BINS; TAKES=$DARWIN_BINS ;;
  *) [ "$ANY_OS" = 1 ] || stop "this is $SYSTEM, neither Linux nor darwin: an archive is built on the system it is for (--any-os only to try the script)"
     DEFAULT_BINS=$LINUX_DEFAULT; TAKES=$ALL_BINS ;;
esac
[ -n "$BINS" ] || BINS=$DEFAULT_BINS
for bin in $BINS; do
  case " $TAKES " in *" $bin "*) ;; *) stop "$bin is not packaged for $SYSTEM; $SYSTEM takes: $TAKES" ;; esac
done
# darwin: what BUILD-INFO says of the Mac and its tools, each read before anything is built.
if [ "$SYSTEM" = darwin ]; then
  for tool in sw_vers xcodebuild xcrun; do
    command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed: BUILD-INFO names macOS, Xcode and the SDK"
  done
  fact MACOS_VERSION sw_vers -productVersion
  fact MACOS_BUILD sw_vers -buildVersion
  # Fails where only the Command Line Tools are selected (xcode-select -p).
  fact XCODE_SAYS xcodebuild -version
  fact SDK_VERSION xcrun --show-sdk-version
  fact SDK_BUILD xcrun --show-sdk-build-version
  fact TARGET_SAYS rustc --print deployment-target
  XCODE_VERSION=$(printf '%s\n' "$XCODE_SAYS" | sed -n '1p')
  XCODE_BUILD=$(printf '%s\n' "$XCODE_SAYS" | sed -n 's/^Build version //p')
  [ -n "$XCODE_BUILD" ] || stop "xcodebuild -version names no build version: $XCODE_SAYS"
  # "MACOSX_DEPLOYMENT_TARGET=11.0"
  TARGET_VERSION=${TARGET_SAYS#*=}
fi
COMMIT=$(git rev-parse --verify HEAD 2>/dev/null) || stop "the checkout has no commit"
SHORT=$(git rev-parse --short=12 HEAD) || stop "cannot abbreviate the commit"
CHANGED=$(git status --porcelain --untracked-files=no) || stop "git status failed"
[ -z "$CHANGED" ] || stop "tracked files differ from the commit $SHORT: only a commit is packaged (git status --short)"
UNTRACKED=$(git ls-files --others --exclude-standard) || stop "git ls-files failed"
[ -z "$UNTRACKED" ] || stop "there are untracked files, which a build may take in: remove or commit them (git status --short)"
for bin in $BINS; do
  spec "$bin"
  for f in $CONTRIB; do [ -f "$f" ] || stop "the commit $SHORT has no $f, which ships with $bin"; done
done
RELEASE=$(release_of "$COMMIT" "$RELEASE") || exit 2
[ -n "$OUT" ] || OUT=$TOP/target/package
mkdir -p "$OUT" || stop "cannot make $OUT"
OUT=$(cd "$OUT" && pwd -P)
NAME=procession-$SHORT-$ARCH-$SYSTEM
WORK=$OUT/.work-$$
rm -rf "$WORK"
mkdir "$WORK" "$WORK/$NAME" "$WORK/$NAME/bin" "$WORK/$NAME/contrib" || stop "cannot make $WORK"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "packaging the commit $COMMIT (${RELEASE:-no release}) for $ARCH $SYSTEM: $BINS"

# -- the builds: one cargo call per binary, so that no package's features reach another's build ------------------------
INFO=$WORK/$NAME/BUILD-INFO
{
  echo "commit: $COMMIT"
  if [ -n "$RELEASE" ]; then echo "release: $RELEASE"; fi
  echo "system: $SYSTEM $ARCH"
  if [ "$SYSTEM" = darwin ]; then
    echo "macos: $MACOS_VERSION ($MACOS_BUILD)"
    echo "xcode: $XCODE_VERSION ($XCODE_BUILD)"
    echo "sdk: $SDK_VERSION ($SDK_BUILD)"
    echo "deployment target: $TARGET_VERSION"
  fi
  if [ -r /etc/os-release ]; then sed -n 's/^PRETTY_NAME=//p' /etc/os-release | tr -d '"' | sed 's/^/distribution: /'; fi
  if command -v ldd >/dev/null 2>&1; then ldd --version 2>&1 | sed -n '1s/^/libc: /p'; fi
  echo "rustc: $(rustc --version)"
  echo "cargo: $(cargo --version)"
  echo "profile: release, --locked"
  if [ "$SYSTEM" = darwin ]; then echo "signature: the linker's ad-hoc one only; sign before use (doc/mvp-install.md)"; fi
} > "$INFO"
for bin in $BINS; do
  spec "$bin"
  MESSAGES=$WORK/$bin.json
  set -- build --release --locked $OFFLINE -p "$PKG" --bin "$bin" --message-format=json
  [ -z "$FEATURES" ] || set -- "$@" --features "$FEATURES"
  echo "== cargo $*"
  # PROBE_BUILT_FROM: probe, page, player and pledge say which commit they were built from; given here so that it does not depend on git at build time.
  # PLEDGE_RELEASE: the release pledge says it is; empty for none.
  PROBE_BUILT_FROM=$SHORT PLEDGE_RELEASE=$RELEASE cargo "$@" > "$MESSAGES" || fail "the build of $bin failed"
  BAD=$(forbidden_in "$MESSAGES")
  [ -z "$BAD" ] || fail "the build of $bin has a feature that must not be packaged: $BAD"
  EXE=$(executable_in "$MESSAGES" "$bin") || fail "cannot tell where cargo put the binary $bin"
  [ -x "$EXE" ] || fail "$EXE is not an executable"
  cp "$EXE" "$WORK/$NAME/bin/$bin" || fail "cannot copy $EXE"
  echo "binary: $bin (package $PKG, features: ${FEATURES:-default})" >> "$INFO"
  # The keys the built binary accepts, from itself: the archive is built on its target, so it runs here.
  if [ -n "$KEYS" ]; then
    LINES=$("$WORK/$NAME/bin/$bin" "$KEYS") || fail "$bin $KEYS failed, so BUILD-INFO cannot say which settings keys it accepts"
    [ -n "$LINES" ] || fail "$bin $KEYS printed nothing, so BUILD-INFO cannot say which settings keys it accepts"
    printf '%s\n' "$LINES" | sed "s|^|keys: $bin |" >> "$INFO" || fail "cannot write the keys of $bin"
  fi
  # Each file under the name of the crate it lies in: crates/<crate>/contrib/<file> becomes contrib/<crate>/<file>.
  for f in $CONTRIB; do
    crate=${f#crates/}; crate=${crate%%/*}
    mkdir -p "$WORK/$NAME/contrib/$crate" || fail "cannot make contrib/$crate"
    cp "$f" "$WORK/$NAME/contrib/$crate/" || fail "cannot copy $f"
  done
done

# -- the archive: sorted names, fixed modes, owner 0:0, the commit's time ----------------------------------------------------
cd "$WORK" || fail "cannot enter $WORK"
( cd "$NAME" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r f; do sum256 "$f"; done ) \
  > "$NAME/SHA256SUMS" || fail "cannot write the digests"
[ -s "$NAME/SHA256SUMS" ] || fail "the digests are empty"
STAMP=$(TZ=UTC git -C "$TOP" show -s --format=%cd --date=format-local:%Y%m%d%H%M.%S HEAD) || fail "cannot read the commit's time"
find "$NAME" -type d -exec chmod 0755 {} + || fail "chmod failed"
find "$NAME" -type f -exec chmod 0644 {} + || fail "chmod failed"
chmod 0755 "$NAME"/bin/* || fail "chmod failed"
find "$NAME" -exec env TZ=UTC touch -t "$STAMP" {} + || fail "touch failed"
find "$NAME" | LC_ALL=C sort > list || fail "cannot list the files"
if tar --version 2>/dev/null | grep -q 'GNU tar'; then OWNER="--owner=0 --group=0 --numeric-owner"; else OWNER="--uid 0 --gid 0 --numeric-owner"; fi
# shellcheck disable=SC2086
COPYFILE_DISABLE=1 tar -cf "$NAME.tar" --format=ustar --no-recursion $OWNER -T list || fail "tar failed"
gzip -n -9 "$NAME.tar" || fail "gzip failed"
mv "$NAME.tar.gz" "$OUT/$NAME.tar.gz" || fail "cannot move the archive to $OUT"

# The outer digests: this archive's line replaces an older one of the same name; other archives' lines stay.
cd "$OUT" || fail "cannot enter $OUT"
{ [ -f SHA256SUMS ] && grep -v -F "  $NAME.tar.gz" SHA256SUMS; sum256 "$NAME.tar.gz"; } | LC_ALL=C sort -k 2 > "$WORK/sums" || fail "cannot write SHA256SUMS"
cp "$WORK/sums" SHA256SUMS || fail "cannot write $OUT/SHA256SUMS"

echo
echo "packaged the commit $COMMIT"
echo "  archive: $OUT/$NAME.tar.gz"
echo "  digests: $OUT/SHA256SUMS"
echo "  holds:"
tar -tzf "$NAME.tar.gz" | sed 's/^/    /'
echo "check it where it is unpacked:  cd $NAME && sha256sum -c SHA256SUMS"
