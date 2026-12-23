#!/bin/sh
# no_test_of_probe_writes_to_the_system_log
#
# The tests of p-robe start the program `probe`, and the program writes a line to the system log (`/usr/bin/logger`, by
# absolute path) for every call of the sudo dispatcher, refusals included. Such a line from a test is a false entry in the
# audit trail of whoever runs the test: on a person's Mac, with their login in it. This step runs p-robe's tests in both
# builds, the one a workspace round has (no feature) and the one with `test-verbs`, in a mount namespace of its own in which
# `/usr/bin/logger` is a stand-in that counts its calls and writes nothing, and fails if the count is not 0.
#
#   sh ci/sweep/probe-syslog.sh
#
# Exit 0: no call. 1: a call, a failing test, or a counter that does not count. 2: this system cannot run the step.
# Linux only (a mount namespace needs no privilege there, as in ci/linux/overlay-run.sh); elsewhere it says SKIPPED.
#
# What it shows: that on this system, with the paths the program looks for, no test of p-robe starts logger. What it cannot
# show: a Mac's own logger and its log (the program's route there is the same absolute path; only step 4 of
# ci/package/mac-dry-run.sh on a Mac runs it there). What is not run is named above `targets` below.
#
# The namespace maps the account's own uid and gid only and gives up every capability after the mount, so a test runs as
# the same unprivileged user as everywhere else. Cargo builds inside it, and the build tree is the checkout's.
cd "$(dirname "$0")/../.." || exit 2
if [ "$(uname -s)" != Linux ]; then
  echo "probe-syslog SKIPPED: it counts calls of /usr/bin/logger in a mount namespace, which this system ($(uname -s)) does not have"
  exit 0
fi
for tool in unshare setpriv cargo; do
  command -v "$tool" > /dev/null 2>&1 || { echo "probe-syslog exit 2: $tool is not on the PATH"; exit 2; }
done
[ -x /usr/bin/logger ] || { echo "probe-syslog exit 2: there is no /usr/bin/logger to put the counter over"; exit 2; }

dir=$(mktemp -d "${TMPDIR:-/tmp}/probe-syslog.XXXXXX") || exit 2
trap 'rm -rf "${dir:?}"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

calls="$dir/calls"
# The stand-in: one line per call, with its arguments, and nothing written anywhere else. The path is in its text: the
# program starts logger with an empty environment.
{
  echo '#!/bin/sh'
  echo "echo \"\$*\" >> '$calls'"
  echo 'exit 0'
} > "$dir/logger"
chmod 755 "$dir/logger"

# counted COMMAND...: runs COMMAND with the stand-in over /usr/bin/logger (and /bin/logger where that is a file of its
# own), as the same user and without capabilities. $calls has one line for each call of logger.
counted() {
  : > "$calls"
  unshare --user --mount --map-user="$(id -u)" --map-group="$(id -g)" --keep-caps sh -c '
    stand_in=$1; shift
    mount --bind "$stand_in" /usr/bin/logger || exit 125
    if [ -f /bin/logger ] && ! [ /bin/logger -ef /usr/bin/logger ]; then mount --bind "$stand_in" /bin/logger || exit 125; fi
    exec setpriv --inh-caps=-all --ambient-caps=-all --bounding-set=-all "$@"
  ' sh "$dir/logger" "$@"
}

# The counter has to count: a call by absolute path, as the program makes it, is one line.
counted /usr/bin/logger -t probe-syslog-check "a line the check writes"
rc=$?
count=$(wc -l < "$calls" | tr -d ' ')
if [ "$rc" -ne 0 ] || [ "$count" -ne 1 ]; then
  echo "probe-syslog exit 1: the counter does not count (exit $rc, $count calls for 1 call of /usr/bin/logger)"
  exit 1
fi
echo "probe-syslog: the counter counts (1 call of /usr/bin/logger, 1 line)"

# The tests that run `prover` take it from the profile's directory and build it only where the file is missing (the tests of
# p-robe do not build another package's program), so a `prover` left there by an earlier commit would be the one they run,
# and this step would report the result of an old program against new sources as the change's. It is built here before
# the rounds, in the target directory they run in (cargo does nothing when it is fresh, and a warm check takes seconds).
cargo build --offline -p p-rover --bin prover < /dev/null || { echo "probe-syslog exit 1: the program prover cannot be built"; exit 1; }
echo "probe-syslog: prover is built from this checkout"

# What is run in both rounds: the library's tests but service_tests, the program's, and the test files that start `probe`
# or hold its tables (cli, golden_cli, prover, scripts, strings_from_outside), but the two tests of `probe setup`. Left out
# is what this namespace cannot show: a test that checks that ssh-keygen and the directories above it are root's (service_tests,
# the two setup tests, and with test-verbs harness and stage1, which start pledge) finds them nobody's, because a user
# namespace without root maps no other uid than the account's. Left out too: stage1_http, stage1_sudo and stage2_broker,
# which run the service in this process with its log in memory or need sudo (the step probe-broker runs them).
targets="--lib --bins --test cli --test golden_cli --test prover --test scripts --test strings_from_outside"
skips="--skip service_tests:: --skip setup_if_due_is_a_no_op --skip golden_probe_setup_what_it_writes"

failed=0
# run_round LABEL FEATURE-ARGS...
run_round() {
  label=$1
  shift
  # shellcheck disable=SC2086  # $targets is words
  counted cargo test -p p-robe --offline --no-fail-fast $targets "$@" -- $skips
  rc=$?
  count=$(wc -l < "$calls" | tr -d ' ')
  if [ "$rc" -ne 0 ]; then
    echo "probe-syslog exit 1: the tests of p-robe ($label) failed (exit $rc)"
    failed=1
  fi
  if [ "$count" -ne 0 ]; then
    echo "probe-syslog exit 1: the tests of p-robe ($label) called /usr/bin/logger $count time(s):"
    sed 's/^/  logger /' "$calls"
    failed=1
  else
    echo "probe-syslog: the tests of p-robe ($label): 0 calls of /usr/bin/logger"
  fi
}
run_round "no feature, the workspace round's build"
run_round "feature test-verbs" --features test-verbs
exit $failed
