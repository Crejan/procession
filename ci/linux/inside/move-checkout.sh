#!/bin/sh
# Moves the checkout kept in the build cache to the commit of the bundle run.sh brought, with git:
#   sh move-checkout.sh BUNDLE DEST COMMIT        (as the checkout's owner; not as root)
# Git writes only the files that differ, so cargo rebuilds only what changed. Tracked files are forced to the commit, and
# untracked and ignored files are removed (the build output lies outside the checkout). Then the checks of clone-bundle.sh:
# HEAD is COMMIT, and git reports nothing, ignored files included; otherwise this stops.
# Needs git, id. Nothing in it is special to the container, so tests/run-tests.sh runs it on the Mac.
set -u
stop() { echo "STOP: $*"; exit 2; }
BUNDLE=${1:?usage: sh move-checkout.sh BUNDLE DEST COMMIT}
DEST=${2:?usage: sh move-checkout.sh BUNDLE DEST COMMIT}
COMMIT=${3:?usage: sh move-checkout.sh BUNDLE DEST COMMIT}

command -v git >/dev/null 2>&1 || stop "git is not installed"
[ "$(id -u)" != 0 ] || stop "run this as the checkout's owner, not as root"
case "$COMMIT" in ''|*[!0-9a-f]*) stop "the commit is not a full hexadecimal object name: $COMMIT" ;; esac
[ "${#COMMIT}" -ge 40 ] || stop "the commit must be the full object name (40 characters or more), not an abbreviation: $COMMIT"
[ -f "$BUNDLE" ] || stop "$BUNDLE is not there (run.sh copies it in)"
[ -d "$DEST/.git" ] || stop "$DEST is not a kept checkout (no .git directory)"

run() {
  OUT=$("$@" 2>&1); RC=$?
  if [ "$RC" != 0 ]; then
    echo "STOP: failed: $*"; echo "    exit code: $RC"
    if [ -n "$OUT" ]; then printf '%s\n' "$OUT" | sed 's/^/    | /'; else echo "    | (it printed nothing)"; fi
    exit 2
  fi
}
run git -C "$DEST" bundle verify -q "$BUNDLE"
run git -C "$DEST" fetch -q "$BUNDLE" HEAD
run git -C "$DEST" -c advice.detachedHead=false checkout -q --force --detach FETCH_HEAD
run git -C "$DEST" clean -q -ffdx

HEAD=$(git -C "$DEST" rev-parse --verify HEAD 2>&1) || stop "cannot read the commit of the checkout: $HEAD"
[ "$HEAD" = "$COMMIT" ] || stop "the checkout is at $HEAD, and run.sh read $COMMIT on the Mac: the bundle is not of that commit"
CHANGED=$(git -C "$DEST" status --porcelain --ignored 2>&1) || stop "git status failed in the checkout: $CHANGED"
[ -z "$CHANGED" ] || { echo "STOP: the checkout has files that are not the commit's:"; printf '%s\n' "$CHANGED" | sed 's/^/    | /'; exit 2; }
echo "PASS: $DEST moved to $COMMIT by git, nothing changed, untracked or ignored, owned by $(id -un)"
