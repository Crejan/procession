#!/bin/sh
# a_group_writable_temporary_directory_stops_the_sweep_naming_it: a TMPDIR of mode 0775, or below a directory of that mode, with
# no sticky bit, ends the sweep at once with one line that names the directory and its mode and a non-zero exit, before any step
# and before the sweep makes anything in it; a directory of mode 0755, 0700 or a sticky 1777 passes. Prints `ok` or `FAIL` for
# each thing, exit 1 if any failed.
cd "$(dirname "$0")/../../.." || exit 2
d=$(mktemp -d "${TMPDIR:-/tmp}/tmpdir-test.XXXXXX") || exit 2
trap 'rm -rf "${d:?}"' EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 60
ulimit -f 20000
failed=0
name=a_group_writable_temporary_directory_stops_the_sweep_naming_it

# The sweep runs in a copy that holds nothing else, so that a fault of the check never starts the checks of this checkout.
R=$d/repo
mkdir -p "$R/ci/sweep" "$d/good" "$d/bad" "$d/open/sub" "$d/sticky" || exit 2
cp ci/sweep/sweep.sh ci/sweep/tmpdir-check.sh "$R/ci/sweep/" || exit 2
chmod 0755 "$d/good"
chmod 0775 "$d/bad"
chmod 0775 "$d/open"
chmod 0755 "$d/open/sub"
chmod 1777 "$d/sticky"

# said WANT-EXIT TMPDIR TEXT: the sweep with that TMPDIR ends with that exit and prints exactly one line with TEXT in it.
said() {
  (cd "$R" && TMPDIR=$2 sh ci/sweep/sweep.sh) > "$d/out" 2>&1 < /dev/null
  rc=$?
  if [ "$rc" = "$1" ] && [ "$(wc -l < "$d/out" | tr -d ' ')" = 1 ] && grep -qF -- "$3" "$d/out"; then
    echo "ok $name: $3"
  else
    echo "FAIL $name: exit $rc, wanted $1 and the one line with: $3"
    sed 's/^/  | /' "$d/out"
    failed=1
  fi
}
# passes TMPDIR: the check alone says nothing and exits 0 (the sweep would go on to its steps).
passes() {
  out=$(sh ci/sweep/tmpdir-check.sh "$1" 2>&1)
  if [ $? = 0 ] && [ -z "$out" ]; then
    echo "ok $name: passes $1"
  else
    echo "FAIL $name: $1 was refused: $out"
    failed=1
  fi
}

# Run by the whole sweep, the sweep ends before its first step, which prints the commit: nothing but the line.
said 2 "$d/bad" "$d/bad (the temporary directory is $d/bad) can be written by its group or by others (mode 0775)"
[ ! -e "$d/bad/sweep" ] && echo "ok $name: nothing made in it" || { echo "FAIL $name: the sweep made $d/bad/sweep"; failed=1; }
# A directory above it counts, and is the one named.
said 2 "$d/open/sub" "$d/open (the temporary directory is $d/open/sub) can be written by its group or by others (mode 0775)"
# A directory the sweep would make is judged by the nearest one that exists.
said 2 "$d/bad/new/er" "$d/bad (the temporary directory is $d/bad/new/er)"
passes "$d/good"
passes "$d/sticky"
exit "$failed"
