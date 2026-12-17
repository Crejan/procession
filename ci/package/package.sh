#!/bin/sh
# Release binaries of the checkout this script lies in, with their units and example settings, as one archive for the
# system and architecture it runs on, and a file of digests. Run it ON a machine of the target: Linux (Debian 13, or the
# container of ci/linux) or a Mac (darwin). Nothing is cross-built, nothing is uploaded, nothing is signed.
#   sh ci/package/package.sh [OPTIONS] [BINARY...]
# The binaries per system; a name the system does not take is refused:
#   linux   default player page porter preserve; takes any of ALL_BINS
#   darwin  default pledge pact preserve preserve-helper; takes these four only
# It makes, in the output directory:
#   procession-<commit, 12 characters>-<architecture>-<system>.tar.gz     (system: linux or darwin)
#   SHA256SUMS                      the digest of that archive (a line of another archive in it is kept)
# and in the archive, under one directory of the same name:
#   BUILD-INFO                      the commit, the release if it is one, each binary with its package and features and the settings keys it
#                                   accepts, the toolchain, the machine; on darwin also macOS, Xcode, the SDK, the
#                                   deployment target, and that the binaries carry only the linker's ad-hoc signature; for a
#                                   release on darwin the line "package form: holder ..., dialog ...", which pledge has built in
#   SHA256SUMS                      the digests of the files below
#   bin/<binary>                    mode 0755
#   contrib/<crate>/<file>          units and example files, under the crate they lie in, mode 0644
#
# What is the same on every run of one commit: the names, the order and the modes of the entries, their owner (0:0) and
# their time (the commit's). What is not known to be the same: the binaries' bytes (toolchain, C compiler, the path
# of the checkout), and so the digests.
#
# No release build can move its clock: tokio's feature test-util, with which a program pauses and advances tokio's clock,
# is refused in the normal dependencies of what is built (doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md).
# A build checks each of its packages before building it.
#   sh ci/package/package.sh --check-clock [--offline]
# checks every package a release ships, for every target, and builds nothing: wheel.sh and the sweep run it. It asks
# `cargo tree`, so it reads what the manifests and Cargo.lock resolve to. It cannot see a clock that product code moves by
# itself, one another dependency offers, tokio's code under another package's name, or a build these scripts do not make.
#
# Exit code: 0 the archive is made (--check-clock: no package has it); 1 the build, the packing or a check failed; 2 it
# could not start (a STOP line says why).
set -u

ALL_BINS="player page porter pledge pact probe prover p-usher place plumber preserve"
# Linux: what the guests run (player, page, porter), and preserve; any of ALL_BINS may be named instead. A release carries this set: its workflow names no binary.
LINUX_DEFAULT="player page porter preserve"
# darwin: what the person's Mac runs; the default and the only binaries darwin takes.
DARWIN_BINS="pledge pact preserve preserve-helper"
# A release's pledge on a Mac has its key holder and its dialog program built in (crates/p-ledge/src/package_form.rs): the
# holder identifier the release is signed under and the dialog's place, which ci/package/sign-mac.sh and the package keep
# (sign-mac.sh has the same lines; ci/package/tests/run-tests.sh checks that they agree).
MAC_CALLER_ID=de.c-it-work.procession.pledge
MAC_HOLDER_ID=de.c-it-work.procession.pledge.holder
MAC_LIBEXEC=/usr/local/libexec/pledge
MAC_DIALOG=$MAC_LIBEXEC/pledge-dialog
MAC_HOLDER_PROGRAM=$MAC_LIBEXEC/pledge-key-holder.app/Contents/MacOS/pledge-key-holder
# The launch agent that runs `pledge serve` in the person's session: its label, and the pledge the package installs.
MAC_SERVE_ID=$MAC_CALLER_ID.serve
MAC_PLEDGE_PROGRAM=/usr/local/bin/pledge
# The Mach service of that agent, over which pledge serves preserve's bound key (doc/adr/preserves-bound-key-only-over-xpc.md).
MAC_BOUND_SERVICE=$MAC_CALLER_ID.bound
# And the one over which it gives preserve the site's backup target (doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md).
MAC_TARGET_SERVICE=$MAC_CALLER_ID.target
# preserve's snapshot helper on a Mac (crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md): its code signing identifier
# and where the package puts it; its launch daemon's property list lies in the archive under libexec/daemons.
MAC_PRESERVE_HELPER_ID=de.c-it-work.procession.preserve.helper
MAC_PRESERVE_HELPER_PROGRAM=/usr/local/libexec/preserve/preserve-helper
# The launch agent that runs `preserve serve` in the person's session (crates/p-reserve/mac/package): its label, and the
# preserve the package installs.
MAC_PRESERVE_SERVE_ID=de.c-it-work.procession.preserve.serve
MAC_PRESERVE_PROGRAM=/usr/local/bin/preserve
# The Mac apps a release carries, by name (mac/apps): the product <name>-app, the bundle apps/<name>.app in the archive under
# the identifier de.c-it-work.procession.<name>.app (sign-mac.sh has the same list; ci/package/tests/run-tests.sh checks it).
# An app joins with its name here and in sign-mac.sh, uninstall.sh and mac/apps/bundle/<name>.plist.
MAC_APPS="pledge preserve"
# The package of the wheel, which wheel.sh builds: a release ships it beside the archives.
WHEEL_PKG=p-ermit-py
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
  --team TEAMID, --holder-profile PATH
                for a release's pledge on a Mac, and only then, both: the team of the Developer ID the release is signed
                with, and the Developer ID provisioning profile for the App ID of the key holder
                ($MAC_HOLDER_ID). The archive then also holds the key holder (the bundle with that profile in it, its
                entitlements), the dialog program, the property lists of the holder's two launch agents, the property
                list of the launch agent of pledge serve and the apps of pledge and preserve (built with swift from mac/apps), which
                sign-mac.sh signs and packs; pledge has the holder and the dialog built in
  --offline     pass --offline to cargo (the crates are fetched already)
  --check-clock build nothing: refuse tokio's test-util in the normal dependencies of every package a release ships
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
    # With its repository engine (engine-rustic), without which no verb opens a repository. Nothing under contrib, no keys.
    preserve) PKG=p-reserve; FEATURES=engine-rustic ;;
    # The root helper of a Mac: another binary of the same package, packaged for darwin only.
    preserve-helper) PKG=p-reserve ;;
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

# clock_check PACKAGE [FEATURES]: fails if tokio has the feature test-util among the normal dependencies of PACKAGE built
# with FEATURES, on any target. Dev-dependencies count for tests only, build scripts run on the machine that builds.
clock_check() {
  pkg=$1
  set -- tree --locked $OFFLINE -p "$pkg" --target all -e normal --prefix none --format '{p}|{f}' ${2:+--features "$2"}
  tree=$(cargo "$@") || fail "cargo tree failed for $pkg, so its clock is not checked (offline it needs the crates of every target: cargo fetch --locked)"
  case "$tree" in "$pkg v"*) ;; *) fail "cargo tree did not list $pkg, so its clock is not checked" ;; esac
  ! printf '%s\n' "$tree" | grep -Eq '^tokio v[^|]*\|([^ ]*,)?test-util(,| |$)' \
    || fail "$pkg has tokio's feature test-util among its normal dependencies: a release build must not move its clock (who turns it on: cargo tree -p $pkg --target all -e features,normal -i tokio, with the features it is built with)"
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

# package_form SYSTEM RELEASE BINS: what the pledge of that build has built in (crates/p-ledge/src/package_form.rs), as one line,
# the key holder's identifier and the dialog program's path; nothing where it has none. Only the pledge of a release on darwin
# has them; a build without a release and a build for another system keeps the choice with config.json.
package_form() {
  [ "$1" = darwin ] && [ -n "$2" ] || return 0
  case " $3 " in *" pledge "*) echo "$MAC_HOLDER_ID $MAC_DIALOG" ;; esac
}

# preserve_form SYSTEM RELEASE BINS: what the preserve of that build has built in (crates/p-reserve/build.rs), the release it
# is: a Mac release's preserve never takes the development form (doc/adr/a-release-build-never-takes-the-development-form.md).
# Nothing for a build without a release and for another system: that is the build from the checkout.
preserve_form() {
  [ "$1" = darwin ] && [ -n "$2" ] || return 0
  case " $3 " in *" preserve "*) echo "$2" ;; esac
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
CHECK_CLOCK=0
TEAM=
HOLDER_PROFILE=
BINS=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) [ "$#" -ge 2 ] || stop "--out needs a directory"; OUT=$2; shift 2 ;;
    --offline) OFFLINE=--offline; shift ;;
    --release) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--release needs a tag"; RELEASE=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--team needs a team's id"; TEAM=$2; shift 2 ;;
    --holder-profile) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--holder-profile needs the path of a file"; HOLDER_PROFILE=$2; shift 2 ;;
    --any-os) ANY_OS=1; shift ;;
    --check-clock) CHECK_CLOCK=1; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) stop "unknown option: $1 (sh ci/package/package.sh --help)" ;;
    *) spec "$1" || stop "$1 is not a binary of this workspace; the binaries are: $ALL_BINS"
       case " $BINS " in *" $1 "*) stop "$1 is named twice" ;; esac
       BINS="$BINS $1"; shift ;;
  esac
done

# -- the clock check alone: every binary of either system, and the wheel -----------------------------------------------
if [ "$CHECK_CLOCK" = 1 ]; then
  [ -z "$OUT$RELEASE$TEAM$HOLDER_PROFILE$BINS" ] && [ "$ANY_OS" = 0 ] || stop "--check-clock takes --offline only"
  cd "$(dirname "$0")/../.." || stop "cannot find the checkout of this script"
  checked=
  for bin in $ALL_BINS $DARWIN_BINS; do
    spec "$bin" || fail "$bin has no spec"
    case " $checked " in *" $PKG:$FEATURES "*) continue ;; esac
    checked="$checked $PKG:$FEATURES"
    clock_check "$PKG" "$FEATURES"
  done
  clock_check "$WHEEL_PKG"
  echo "no package of a release has tokio's test-util among its normal dependencies"
  exit 0
fi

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
  # The SDK is named: without a name xcrun takes the SDK of the selected Command Line Tools, which Xcode's xcodebuild refuses
  # where Xcode is only given as DEVELOPER_DIR (seen on 2026-12-16). swiftc and swift build take SDKROOT, a path, instead.
  fact SDK_VERSION xcrun --sdk macosx --show-sdk-version
  fact SDK_BUILD xcrun --sdk macosx --show-sdk-build-version
  fact SDK_PATH xcrun --sdk macosx --show-sdk-path
  SDKROOT=$SDK_PATH
  export SDKROOT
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
# The package form: a release's pledge on a Mac always uses the key holder and the dialog program at their fixed places and
# does not start without them; config.json cannot turn that off. A build without a release, and any other system, has
# neither: the choice stays with config.json. The archive then holds the holder and the dialog program as well.
FORM=$(package_form "$SYSTEM" "$RELEASE" "$BINS")
FORM_HOLDER=${FORM% *} FORM_DIALOG=${FORM#* }
PRESERVE_FORM=$(preserve_form "$SYSTEM" "$RELEASE" "$BINS")
if [ -n "$FORM_HOLDER" ]; then
  [ -n "$TEAM" ] && [ -n "$HOLDER_PROFILE" ] \
    || stop "the pledge of a release on a Mac has its key holder built in, and the archive holds it: give --team TEAMID and --holder-profile PATH"
  printf '%s\n' "$TEAM" | LC_ALL=C grep -qx '[A-Z0-9]\{10\}' || stop "--team is the team's id: ten capital letters or digits"
  case "$HOLDER_PROFILE" in /*) ;; *) stop "--holder-profile is an absolute path" ;; esac
  [ -f "$HOLDER_PROFILE" ] && [ ! -L "$HOLDER_PROFILE" ] && [ -r "$HOLDER_PROFILE" ] \
    || stop "--holder-profile is no readable file (a link is none): $HOLDER_PROFILE"
  for tool in make swiftc; do command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed: the key holder and the dialog program are built with it"; done
  command -v swift >/dev/null 2>&1 || stop "swift is not installed: the apps are built with it (mac/apps/README.md, what the Mac needs)"
else
  [ -z "$TEAM$HOLDER_PROFILE" ] || stop "--team and --holder-profile are for the pledge of a release on a Mac, and none is built here"
fi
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
  if [ -n "$FORM_HOLDER" ]; then echo "package form: holder $FORM_HOLDER, dialog $FORM_DIALOG"; fi
  if [ -n "$PRESERVE_FORM" ]; then echo "preserve's form: release $PRESERVE_FORM"; fi
} > "$INFO"
for bin in $BINS; do
  spec "$bin"
  clock_check "$PKG" "$FEATURES"
  MESSAGES=$WORK/$bin.json
  # json-render-diagnostics: the artifacts' messages go to the file, and the compiler's errors, with file and line, to
  # standard error as cargo always writes them. With --message-format=json they would lie in the file only.
  set -- build --release --locked $OFFLINE -p "$PKG" --bin "$bin" --message-format=json-render-diagnostics
  [ -z "$FEATURES" ] || set -- "$@" --features "$FEATURES"
  echo "== cargo $*"
  # PROBE_BUILT_FROM: probe, page, player and pledge say which commit they were built from; given here so that it does not depend on git at build time.
  # PLEDGE_RELEASE: the release pledge says it is; empty for none. PLEDGE_PACKAGE_*: the package form of pledge, empty for
  # none, whatever the environment of this run holds. PRESERVE_PACKAGE_RELEASE: the same for preserve's form.
  PROBE_BUILT_FROM=$SHORT PLEDGE_RELEASE=$RELEASE PLEDGE_PACKAGE_HOLDER_ID=$FORM_HOLDER PLEDGE_PACKAGE_DIALOG=$FORM_DIALOG \
    PRESERVE_PACKAGE_RELEASE=$PRESERVE_FORM cargo "$@" > "$MESSAGES" || fail "the build of $bin failed"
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

# -- the key holder and the dialog program of a release's pledge on a Mac: built from the commit's own files in a copy, so that
# nothing is written in the checkout; unsigned, for sign-mac.sh --------------------------------------------------------------
if [ -n "$FORM_HOLDER" ]; then
  SRC=$WORK/mac-src
  mkdir "$SRC" || fail "cannot make $SRC"
  git -C "$TOP" archive --format=tar HEAD crates/p-ledge/mac | tar -xf - -C "$SRC" || fail "cannot take crates/p-ledge/mac of the commit"
  MAC=$SRC/crates/p-ledge/mac
  [ -d "$MAC/package" ] || fail "the commit has no crates/p-ledge/mac/package: the scripts of the package"
  echo "== make program dialog release-agents (crates/p-ledge/mac of the commit, in a copy)"
  make -C "$MAC" program dialog release-agents TEAM_ID="$TEAM" CALLER_ID="$MAC_CALLER_ID" HOLDER_ID="$MAC_HOLDER_ID" \
    PROFILE="$HOLDER_PROFILE" INSTALLED_PROGRAM="$MAC_HOLDER_PROGRAM" SERVE_ID="$MAC_SERVE_ID" PLEDGE_PROGRAM="$MAC_PLEDGE_PROGRAM" || fail "the key holder and the dialog program were not built"
  LIBEXEC=$WORK/$NAME/libexec
  mkdir "$LIBEXEC" "$LIBEXEC/agents" "$WORK/$NAME/package" || fail "cannot make $LIBEXEC"
  cp -R "$MAC/build/pledge-key-holder.app" "$LIBEXEC/" || fail "cannot copy the key holder's bundle"
  cp "$MAC/build/pledge-key-holder.entitlements" "$MAC/build/pledge-dialog" "$LIBEXEC/" || fail "cannot copy the entitlements and the dialog program"
  cp "$MAC/build/release/$MAC_HOLDER_ID.asking.plist" "$MAC/build/release/$MAC_HOLDER_ID.automatic.plist" "$MAC/build/release/$MAC_SERVE_ID.plist" "$LIBEXEC/agents/" \
    || fail "cannot copy the property lists of the launch agents"
  for service in "$MAC_BOUND_SERVICE" "$MAC_TARGET_SERVICE"; do
    grep -qF "<key>$service</key>" "$LIBEXEC/agents/$MAC_SERVE_ID.plist" \
      || fail "the property list of pledge serve does not name the Mach service $service"
  done
  cp "$MAC/package/preinstall" "$MAC/package/postinstall" "$MAC/package/uninstall.sh" "$WORK/$NAME/package/" || fail "cannot copy the package's scripts"
  echo "holder: pledge-key-holder.app (identifier $MAC_HOLDER_ID, the profile in it), dialog: pledge-dialog, unsigned" >> "$INFO"

  # The apps, from the commit's own files in a copy. The first compile of their views is the one a person's Mac does, so a
  # failure names the app, shows the compiler's errors with the paths of the commit, and stops: no archive without them.
  APPS_SRC=$WORK/apps-src
  mkdir "$APPS_SRC" "$WORK/$NAME/apps" || fail "cannot make $APPS_SRC"
  git -C "$TOP" archive --format=tar HEAD mac/apps | tar -xf - -C "$APPS_SRC" || fail "cannot take mac/apps of the commit"
  SWIFT_SAYS=$(swift --version 2>/dev/null | sed -n '1p')
  for app in $MAC_APPS; do
    set -- --package-path "$APPS_SRC/mac/apps" --scratch-path "$WORK/apps-build" -c release --product "$app-app"
    echo "== swift build -c release --product $app-app (mac/apps of the commit, in a copy)"
    swift build "$@" > "$WORK/swift-$app.log" 2>&1
    rc=$?
    sed "s|$APPS_SRC/||g" "$WORK/swift-$app.log"
    if [ "$rc" != 0 ]; then
      echo "---- $app's app did not compile. The compiler's errors, each with its file and line in the commit:" >&2
      sed "s|$APPS_SRC/||g" "$WORK/swift-$app.log" | grep -E '(^|: )(fatal )?error:' | awk '!seen[$0]++' | head -n 40 >&2
      fail "$app's app: swift build of mac/apps, product $app-app, ended with $rc (swift: ${SWIFT_SAYS:-unknown}); what the Mac needs: mac/apps/README.md"
    fi
    BUILT=$(swift build "$@" --show-bin-path) || fail "swift does not say where it built $app-app"
    sh "$APPS_SRC/mac/apps/bundle.sh" "$app" "$BUILT/$app-app" "$WORK/$NAME/apps" || fail "the bundle of $app's app was not made"
    echo "app: $app.app (identifier de.c-it-work.procession.$app.app), unsigned; ${SWIFT_SAYS:-swift unknown}" >> "$INFO"
  done
fi

# -- the launch daemon of preserve's snapshot helper on a Mac: the property list of the commit's own files, which names the
# helper where the package puts it; the helper itself is bin/preserve-helper, unsigned, for sign-mac.sh ----------------------
case " $BINS " in
  *" preserve-helper "*)
    DAEMON_SRC=$WORK/preserve-mac-src
    DAEMON_PLIST=$MAC_PRESERVE_HELPER_ID.plist
    mkdir -p "$DAEMON_SRC" "$WORK/$NAME/libexec/daemons" || fail "cannot make libexec/daemons"
    git -C "$TOP" archive --format=tar HEAD crates/p-reserve/mac/package | tar -xf - -C "$DAEMON_SRC" || fail "cannot take crates/p-reserve/mac/package of the commit"
    [ -f "$DAEMON_SRC/crates/p-reserve/mac/package/$DAEMON_PLIST" ] || fail "the commit has no crates/p-reserve/mac/package/$DAEMON_PLIST"
    grep -qF "<string>$MAC_PRESERVE_HELPER_PROGRAM</string>" "$DAEMON_SRC/crates/p-reserve/mac/package/$DAEMON_PLIST" \
      || fail "the property list of the helper does not name $MAC_PRESERVE_HELPER_PROGRAM, where the package puts it"
    cp "$DAEMON_SRC/crates/p-reserve/mac/package/$DAEMON_PLIST" "$WORK/$NAME/libexec/daemons/" || fail "cannot copy the property list of the helper"
    echo "helper: preserve-helper (identifier $MAC_PRESERVE_HELPER_ID, launch daemon libexec/daemons/$DAEMON_PLIST), unsigned" >> "$INFO"
    ;;
esac

# -- the launch agent of `preserve serve` on a Mac: the property list of the commit's own files, which names preserve where the
# package puts it -------------------------------------------------------------------------------------------------------------
if [ "$SYSTEM" = darwin ]; then
  case " $BINS " in
    *" preserve "*)
      AGENT_SRC=$WORK/preserve-agent-src
      AGENT_PLIST=$MAC_PRESERVE_SERVE_ID.plist
      mkdir -p "$AGENT_SRC" "$WORK/$NAME/libexec/agents" || fail "cannot make libexec/agents"
      git -C "$TOP" archive --format=tar HEAD crates/p-reserve/mac/package | tar -xf - -C "$AGENT_SRC" || fail "cannot take crates/p-reserve/mac/package of the commit"
      [ -f "$AGENT_SRC/crates/p-reserve/mac/package/$AGENT_PLIST" ] || fail "the commit has no crates/p-reserve/mac/package/$AGENT_PLIST"
      grep -qF "<string>$MAC_PRESERVE_PROGRAM</string>" "$AGENT_SRC/crates/p-reserve/mac/package/$AGENT_PLIST" \
        || fail "the property list of preserve serve does not name $MAC_PRESERVE_PROGRAM, where the package puts it"
      cp "$AGENT_SRC/crates/p-reserve/mac/package/$AGENT_PLIST" "$WORK/$NAME/libexec/agents/" || fail "cannot copy the property list of preserve serve"
      echo "preserve's agent: libexec/agents/$AGENT_PLIST" >> "$INFO"
      ;;
  esac
fi

# -- the archive: sorted names, fixed modes, owner 0:0, the commit's time ----------------------------------------------------
cd "$WORK" || fail "cannot enter $WORK"
( cd "$NAME" && find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r f; do sum256 "$f"; done ) \
  > "$NAME/SHA256SUMS" || fail "cannot write the digests"
[ -s "$NAME/SHA256SUMS" ] || fail "the digests are empty"
STAMP=$(TZ=UTC git -C "$TOP" show -s --format=%cd --date=format-local:%Y%m%d%H%M.%S HEAD) || fail "cannot read the commit's time"
find "$NAME" -type d -exec chmod 0755 {} + || fail "chmod failed"
find "$NAME" -type f -exec chmod 0644 {} + || fail "chmod failed"
chmod 0755 "$NAME"/bin/* || fail "chmod failed"
if [ -n "$FORM_HOLDER" ]; then
  chmod 0755 "$NAME/libexec/pledge-dialog" "$NAME/libexec/pledge-key-holder.app/Contents/MacOS/pledge-key-holder" \
    "$NAME/package/preinstall" "$NAME/package/postinstall" "$NAME/package/uninstall.sh" || fail "chmod failed"
  chmod 0755 "$NAME"/apps/*.app/Contents/MacOS/* || fail "chmod failed"
fi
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
