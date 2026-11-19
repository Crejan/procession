#!/bin/sh
# Makes the checkout inside the container from the bundle run.sh brought: one commit, with a real .git directory.
#   sh clone-bundle.sh BUNDLE DEST COMMIT        (as the user who will own the checkout; not as root)
# DEST must be an empty directory of that user's (root makes it, because the directory above is root's). COMMIT is the full
# commit run.sh read on the Mac: the clone must be at exactly that commit, with no file changed, or this stops.
# Needs git, ls, id. It has no part that is special to the container, so tests/run-tests.sh runs it on the Mac.
set -u
stop() { echo "STOP: $*"; exit 2; }
BUNDLE=${1:?usage: sh clone-bundle.sh BUNDLE DEST COMMIT}
DEST=${2:?usage: sh clone-bundle.sh BUNDLE DEST COMMIT}
COMMIT=${3:?usage: sh clone-bundle.sh BUNDLE DEST COMMIT}

# -- preconditions (nothing changed yet) ----------------------------------------------------------------------------
command -v git >/dev/null 2>&1 || stop "git is not installed"
[ "$(id -u)" != 0 ] || stop "run this as the user who will own the checkout, not as root (the root checks refuse a checkout of root's)"
case "$COMMIT" in ''|*[!0-9a-f]*) stop "the commit is not a full hexadecimal object name: $COMMIT" ;; esac
[ "${#COMMIT}" -ge 40 ] || stop "the commit must be the full object name (40 characters or more), not an abbreviation: $COMMIT"
[ -f "$BUNDLE" ] || stop "$BUNDLE is not there (run.sh copies it in)"
[ -d "$DEST" ] || stop "$DEST is not a directory (it is made before this runs)"
[ -w "$DEST" ] || stop "$DEST cannot be written by $(id -un)"
[ -z "$(ls -A "$DEST")" ] || stop "$DEST is not empty: this is not a fresh container, or a clone was made before"

# -- the clone --------------------------------------------------------------------------------------------------------
# init, fetch HEAD, check out without a branch: `git clone` of a bundle that holds only HEAD has no branch to check out.
run() {
  OUT=$("$@" 2>&1); RC=$?
  if [ "$RC" != 0 ]; then
    echo "STOP: failed: $*"; echo "    exit code: $RC"
    if [ -n "$OUT" ]; then printf '%s\n' "$OUT" | sed 's/^/    | /'; else echo "    | (it printed nothing)"; fi
    exit 2
  fi
}
run git -c init.defaultBranch=ci-linux init -q "$DEST"
# (git verifies a bundle only from inside a repository, so this comes after init; a file that is not a bundle stops here.)
run git -C "$DEST" bundle verify -q "$BUNDLE"
run git -C "$DEST" fetch -q "$BUNDLE" HEAD
run git -C "$DEST" -c advice.detachedHead=false checkout -q --detach FETCH_HEAD

# -- what was made is what was asked for ---------------------------------------------------------------------------------
[ -d "$DEST/.git" ] || stop "$DEST/.git is not a directory after the clone"
HEAD=$(git -C "$DEST" rev-parse --verify HEAD 2>&1) || stop "cannot read the commit of the clone: $HEAD"
[ "$HEAD" = "$COMMIT" ] || stop "the clone is at $HEAD, and run.sh read $COMMIT on the Mac: the bundle is not of that commit"
CHANGED=$(git -C "$DEST" status --porcelain 2>&1) || stop "git status failed in the clone: $CHANGED"
[ -z "$CHANGED" ] || { echo "STOP: the clone has files that differ from the commit:"; printf '%s\n' "$CHANGED" | sed 's/^/    | /'; exit 2; }
echo "PASS: $DEST is a clone at $COMMIT, nothing changed, owned by $(id -un)"
