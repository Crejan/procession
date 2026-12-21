#!/bin/sh
# the_mac_apps_step_leaves_nothing_behind: the sweep of this checkout runs its step mac-apps in a repository of this
# test, with stand-ins for cargo, docslint, the Swift compiler and front-checks. They do what was seen of the real ones:
# SwiftPM writes a lock file under TMPDIR (without it /tmp) and its configuration where XDG_CONFIG_HOME says (without
# it in the account's home, whatever HOME is), and `pledge serve` is in a process group of its own and goes on when the
# checks end. It runs once as on Linux (SWEEP_SWIFT) and once as on a Mac (a `uname` that says Darwin and the compiler on
# the PATH). Prints `ok` or `FAIL` for each thing left, exit 1 if anything was. Needs git, perl, pgrep and pkill.
. "$(dirname "$0")/../../hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
cd "$(dirname "$0")/../../.." || exit 2
sweep="$PWD/ci/sweep/sweep.sh"
d=$(mktemp -d "${TMPDIR:-/tmp}/mac-apps-test.XXXXXX") || exit 2
run_dir=
cleanup() {
  [ -z "$run_dir" ] || { pkill -KILL -f -- "$run_dir/"; rm -rf "${run_dir:?}"; }
  rm -rf "${d:?}"
}
trap cleanup EXIT
trap 'exit 130' HUP INT TERM
ulimit -t 60
ulimit -f 20000
# The caller's own would hide where the step lets SwiftPM write.
unset XDG_CONFIG_HOME XDG_CACHE_HOME
failed=0

mkdir -p "$d/bin" "$d/swift/usr/libexec/swift/bin" "$d/repo/ci/sweep" "$d/repo/mac/apps" "$d/tmp" || exit 2
# The sweep refuses a temporary directory its group can write, whatever the caller's umask.
chmod 0755 "$d/tmp" || exit 2
printf '#!/bin/sh\nexit 0\n' > "$d/bin/cargo"
printf '#!/bin/sh\nexit 0\n' > "$d/bin/docslint"
# Says that it serves, in a group of its own by then, and never ends by itself: it waits at a pipe nobody writes to, so
# only a signal ends it. After a red run this test ends it.
mkfifo "$d/serving" "$d/never" || exit 2
cat > "$d/serve" <<'EOF'
#!/bin/sh
echo > "$TEST_DIR/serving"
read -r _ < "$TEST_DIR/never"
EOF
cat > "$d/front-checks" <<'EOF'
#!/bin/sh
printf '%s\n' "$TMPDIR" > "$TEST_DIR/run-dir"
perl -e 'setpgrp; exec @ARGV' sh "$TEST_DIR/serve" serve --state-dir "$TMPDIR/state" > /dev/null 2>&1 &
# until it is in its own group
read -r _ < "$TEST_DIR/serving"
[ "$END" != signal ] || kill -TERM 0
exit 1
EOF
cat > "$d/swift/usr/libexec/swift/bin/swift" <<'EOF'
#!/bin/sh
while [ $# -gt 0 ]; do [ "$1" != --scratch-path ] || scratch=$2; shift; done
: > "$TMPDIR/swiftpm.lock"
mkdir -p "${XDG_CONFIG_HOME:-$TEST_DIR/account-home/.config}/swiftpm" "$scratch/debug"
cp "$TEST_DIR/front-checks" "$scratch/debug/front-checks"
EOF
# The Mac's: the compiler is the one on the PATH, and the system says Darwin.
mkdir -p "$d/mac-bin" || exit 2
cp "$d/swift/usr/libexec/swift/bin/swift" "$d/mac-bin/swift"
real_uname=$(command -v uname)
printf '#!/bin/sh\n[ "$*" != -s ] || { echo Darwin; exit 0; }\nexec %s "$@"\n' "$real_uname" > "$d/mac-bin/uname"
chmod +x "$d/bin/cargo" "$d/bin/docslint" "$d/front-checks" "$d/swift/usr/libexec/swift/bin/swift" "$d/mac-bin/swift" "$d/mac-bin/uname"

cp "$sweep" "$d/repo/ci/sweep/sweep.sh" || exit 2
cp "${sweep%/*}/tmpdir-check.sh" "$d/repo/ci/sweep/tmpdir-check.sh" || exit 2
echo one > "$d/repo/mac/apps/source"
g() { git -C "$d/repo" -c user.name=test -c user.email=test@example.invalid -c core.hooksPath=/dev/null "$@"; }
g init -q && g add . && g commit -qm start || exit 2
echo two > "$d/repo/mac/apps/source"

expect() {
  what=$1
  shift
  if "$@"; then echo "ok   $what"; else echo "FAIL $what"; failed=1; fi
}
no_process() { ! pgrep -f -- "$run_dir/" > /dev/null; }

# MODE=linux: SWEEP_SWIFT names the copy. MODE=mac: the compiler and `uname` of $d/mac-bin. END=red: the checks fail and
# leave pledge serve. END=signal: TERM to the run's process group while it serves.
for mode in linux mac; do
  for end in red signal; do
    rm -rf "${d:?}/tmp/swiftpm.lock" "${d:?}/account-home" "${d:?}/run-dir" "${d:?}/tmp"/sweep-tmp.*
    if [ "$mode" = mac ]; then where="$d/mac-bin:$d/bin:$PATH" swift_copy=; else where="$d/bin:$PATH" swift_copy="$d/swift"; fi
    env SWEEP_MIN_FREE_GB=0 PATH="$where" TMPDIR="$d/tmp" SWEEP_SWIFT="$swift_copy" CARGO_TARGET_DIR="$d/target" TEST_DIR="$d" END=$end \
      perl -e 'setpgrp; exec @ARGV' sh "$d/repo/ci/sweep/sweep.sh" --since HEAD > "$d/$mode-$end.log" 2>&1
    rc=$?
    run_dir=$(cat "$d/run-dir" 2>/dev/null)
    case "$run_dir" in /tmp/sw.*) ;; *) echo "FAIL $mode $end: the checks did not run under a /tmp/sw.* directory"; cat "$d/$mode-$end.log"; run_dir=; exit 1 ;; esac
    wanted=1
    [ "$end" != signal ] || wanted=143
    expect "$mode $end: the run ends $wanted (found $rc)" [ "$rc" -eq "$wanted" ]
    expect "$mode $end: no process of the run is left" no_process
    expect "$mode $end: the directory under /tmp is removed" [ ! -e "$run_dir" ]
    expect "$mode $end: SwiftPM writes nothing beside that directory" [ ! -e "$d/tmp/swiftpm.lock" ]
    [ "$end" != red ] || expect "$mode red: the run's temporary directory is left empty" \
      grep -q '^leaves_nothing_in_the_temporary_directory exit 0' "$d/$mode-red.log"
    [ "$mode" = mac ] || expect "$end: nothing is written into the account's home" [ ! -e "$d/account-home" ]
    pkill -KILL -f -- "$run_dir/"
    rm -rf "${run_dir:?}"
    run_dir=
  done
done
exit $failed
