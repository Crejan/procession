#!/bin/sh
# The wheel of the Python package p_ermit (crates/p-ermit-py) of the commit of the checkout this script lies in, and its
# line in SHA256SUMS. A release is built for x86_64 Linux (Debian 13) and arm64 macOS; nothing is cross-built, nothing
# is uploaded, nothing is signed.
#   sh ci/package/wheel.sh --fetch DIR
#       the maturin of ci/package/maturin.txt, from PyPI by its digest, into the new Python environment DIR (python3
#       with venv and pip). The only step that needs the network, the crates being fetched.
#   sh ci/package/wheel.sh --maturin FILE [--out DIR] [--offline]
#       the wheel, built by that maturin from a copy of the commit, into DIR (default: target/package in the checkout):
#         p_ermit-<version>+g<commit, 12 characters>-cp312-abi3-<platform>.whl
#         SHA256SUMS     its line; lines of other files in it are kept
# Exit code: 0 done; 1 the fetch, the build or a check failed; 2 it could not start (a STOP line says why).
set -u

# The glibc of the release's build, Debian 13: the same bound as the archive's programs have.
LINUX_PLATFORM=manylinux_2_41_x86_64

stop() { echo "STOP: $*" >&2; exit 2; }
fail() { echo "FAIL: $*" >&2; exit 1; }
sum256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

FETCH='' MATURIN='' OUT='' OFFLINE=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --fetch) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--fetch needs a directory"; FETCH=$2; shift 2 ;;
    --maturin) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--maturin needs the program"; MATURIN=$2; shift 2 ;;
    --out) [ "$#" -ge 2 ] && [ -n "$2" ] || stop "--out needs a directory"; OUT=$2; shift 2 ;;
    --offline) OFFLINE=--offline; shift ;;
    -h|--help) sed -n '2,/^set -u/p' "$0" | sed '$d'; exit 0 ;;
    *) stop "unknown argument: $1 (sh ci/package/wheel.sh --help)" ;;
  esac
done
TOP=$(cd "$(dirname "$0")/../.." && pwd -P) || stop "cannot find the checkout of this script"
PIN=$TOP/ci/package/maturin.txt
WANTED=$(sed -n 's/^maturin==\([0-9][0-9.]*\) .*/\1/p' "$PIN") || stop "cannot read $PIN"
[ -n "$WANTED" ] || stop "$PIN names no maturin==x.y.z"

if [ -n "$FETCH" ]; then
  [ -z "$MATURIN$OUT$OFFLINE" ] || stop "--fetch takes no other option"
  [ ! -e "$FETCH" ] || stop "$FETCH is there already: name a new directory"
  python3 -m venv "$FETCH" || fail "python3 -m venv $FETCH failed (Debian: the package python3-venv)"
  "$FETCH/bin/python" -m pip install --quiet --disable-pip-version-check --require-hashes --no-deps --only-binary=:all: \
    -r "$PIN" || fail "pip could not install the maturin of $PIN"
  echo "$FETCH/bin/maturin: maturin $WANTED"
  exit 0
fi

# -- preconditions (nothing changed yet) ------------------------------------------------------------------------------
[ -n "$MATURIN" ] || stop "--maturin FILE (sh ci/package/wheel.sh --fetch DIR makes DIR/bin/maturin)"
case "$MATURIN" in /*) ;; *) MATURIN=$PWD/$MATURIN ;; esac
[ -x "$MATURIN" ] || stop "$MATURIN is not a program"
SAYS=$("$MATURIN" --version) || stop "$MATURIN --version failed"
[ "$SAYS" = "maturin $WANTED" ] || stop "$MATURIN is \"$SAYS\", and $PIN pins maturin $WANTED"
for tool in git cargo tar sed grep sort uname; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed"
done
command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || stop "neither sha256sum nor shasum is installed"
case "$(uname -s) $(uname -m)" in
  "Linux x86_64") PLATFORM=$LINUX_PLATFORM ;;
  "Darwin arm64") PLATFORM='macosx_*_arm64' ;;
  *) stop "a release has a wheel for x86_64 Linux and arm64 macOS only, not for $(uname -s) $(uname -m)" ;;
esac
cd "$TOP" || stop "cannot enter $TOP"
[ "$(git rev-parse --show-toplevel 2>/dev/null)" = "$TOP" ] || stop "$TOP is not the top of a git checkout"
COMMIT=$(git rev-parse --verify HEAD 2>/dev/null) || stop "the checkout has no commit"
SHORT=$(git rev-parse --short=12 HEAD) || stop "cannot abbreviate the commit"
CHANGED=$(git status --porcelain --untracked-files=no) || stop "git status failed"
[ -z "$CHANGED" ] || stop "tracked files differ from the commit $SHORT: only a commit is packaged (git status --short)"
[ -n "$OUT" ] || OUT=$TOP/target/package
mkdir -p "$OUT" || stop "cannot make $OUT"
OUT=$(cd "$OUT" && pwd -P)
WORK=$OUT/.wheel-$$
rm -rf "$WORK"
mkdir "$WORK" "$WORK/src" "$WORK/dist" || stop "cannot make $WORK"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# -- the copy of the commit, whose version carries the commit -----------------------------------------------------------
git archive --format=tar -o "$WORK/src.tar" HEAD || fail "git archive failed"
tar -xf "$WORK/src.tar" -C "$WORK/src" || fail "cannot unpack the copy of the commit"
PROJECT=$WORK/src/crates/p-ermit-py/pyproject.toml
BASE=$(sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' "$PROJECT") || fail "cannot read $PROJECT"
case "$BASE" in ''|*[!0-9.]*) fail "pyproject.toml of p-ermit-py names no one version = \"x.y.z\"" ;; esac
# "g": a part of a local version that is digits only would be read as a number and lose its leading zeros.
VERSION=$BASE+g$SHORT
sed "s/^version = \"$BASE\"\$/version = \"$VERSION\"/" "$PROJECT" > "$WORK/pyproject.toml" || fail "cannot write the version"
cp "$WORK/pyproject.toml" "$PROJECT" || fail "cannot write the version"

# -- the build ----------------------------------------------------------------------------------------------------------
# No release build moves its clock: the commit's own check, in the copy (package.sh, --check-clock).
sh "$WORK/src/ci/package/package.sh" --check-clock $OFFLINE || fail "the wheel is not built: the check of the clock failed"
TARGET=${CARGO_TARGET_DIR:-$TOP/target}/wheel
SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD) || fail "cannot read the commit's time"
export SOURCE_DATE_EPOCH
set -- build --release --locked $OFFLINE --out "$WORK/dist"
[ "$PLATFORM" != "$LINUX_PLATFORM" ] || set -- "$@" --compatibility "$LINUX_PLATFORM"
echo "== maturin $* (the commit $COMMIT)"
# In the copy, so that its .cargo/config.toml holds for the build.
( cd "$WORK/src/crates/p-ermit-py" && CARGO_TARGET_DIR=$TARGET "$MATURIN" "$@" ) || fail "the build of the wheel failed"

# -- what came out ------------------------------------------------------------------------------------------------------
WHEEL=$(ls "$WORK/dist") || fail "cannot list $WORK/dist"
# shellcheck disable=SC2254 # PLATFORM is a pattern.
case "$WHEEL" in
  "p_ermit-$VERSION-cp312-abi3-"$PLATFORM.whl) ;;
  *) fail "maturin made \"$WHEEL\", not the one wheel p_ermit-$VERSION-cp312-abi3-$PLATFORM.whl" ;;
esac
# The wheel is loaded where there is a Python it is for; the macOS system's may be older.
if python3 -c 'import sys; sys.exit(sys.version_info < (3, 12))' 2>/dev/null; then
  mkdir "$WORK/unpacked" || fail "cannot make $WORK/unpacked"
  python3 -m zipfile -e "$WORK/dist/$WHEEL" "$WORK/unpacked" || fail "cannot unpack $WHEEL"
  python3 -I -B -c 'import sys; sys.path.insert(0, sys.argv[1]); import p_ermit.adapter, p_ermit.json, p_ermit.settings, p_ermit.text; p_ermit.json.loads("{}")' \
    "$WORK/unpacked" || fail "the wheel $WHEEL cannot be imported"
  echo "loaded: $WHEEL"
else
  echo "SKIPPED: $WHEEL was not loaded: there is no python3 of 3.12 or later"
fi
mv "$WORK/dist/$WHEEL" "$OUT/$WHEEL" || fail "cannot move the wheel to $OUT"
cd "$OUT" || fail "cannot enter $OUT"
{ [ -f SHA256SUMS ] && grep -v -F "  $WHEEL" SHA256SUMS; sum256 "$WHEEL"; } | LC_ALL=C sort -k 2 > "$WORK/sums" || fail "cannot write SHA256SUMS"
cp "$WORK/sums" SHA256SUMS || fail "cannot write $OUT/SHA256SUMS"

echo
echo "packaged the commit $COMMIT"
echo "  wheel: $OUT/$WHEEL"
echo "  digests: $OUT/SHA256SUMS"
