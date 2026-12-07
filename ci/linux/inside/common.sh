#!/bin/sh
# Shared by the steps that run inside the container. Sourced (`. "$HERE/common.sh"`), never run. It only defines things.
# Every step enters as root (`container exec` without a user) and runs what belongs to the user through `su - builder -c`,
# the way the workspace's own scripts build "as the checkout's owner in a login shell".

# Root's PATH is written out: what `container exec` gives is not known, and useradd, visudo, rsyslogd and sshd are in sbin.
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
export PATH

BUILDER=builder            # the account that builds and tests (made by the Containerfile)
WORK=/work                 # the work volume
CHECKOUT=$WORK/procession  # the clone of the commit under test, owned by $BUILDER
CARGO_HOME_DIR=$WORK/cargo-home   # the same path as CARGO_HOME in /etc/profile.d/ci-rust.sh
TARGET_DIR=$WORK/target    # the builder's build output: CARGO_TARGET_DIR in /etc/profile.d/ci-target.sh (prepare writes it)
ROOT_TARGET=$WORK/target-root     # root's build output (usher-linux-rt)
PACKAGE_TARGET=$WORK/target-package   # the release build of the step package: new every time, never the cache
PACKAGE_DIR=$WORK/package  # the archive the step package makes
OUT=/ci/out                # what goes back to the Mac
# Where a2-check-rule.sh looks for the audit lines besides the journal; the syslog step proves that one of them gets them.
SYSLOG_FILES="/var/log/auth.log /var/log/syslog /var/log/messages /var/log/secure"

# The strict switches: with each set, a test that would say SKIPPED fails instead. What each guards is in README.md.
STRICT_ENV="PACT_REQUIRE_TCP=1 P_ERMIT_REQUIRE_PTY=1 P_ERMIT_REQUIRE_PYTHON=1 PLEDGE_REQUIRE_SSHD=1 PRESERVE_REQUIRE_SSHD=1 PRESERVE_TESTS_STRICT=1 PLACE_TESTS_STRICT=1 PLAYER_TESTS_STRICT=1"

pass() { echo "PASS: $*"; }
fail() { echo "FAIL: $*"; FAILED=1; }
# stop: a precondition is missing or something the rest depends on failed; nothing after this is meaningful.
stop() { echo "STOP: $*"; exit 2; }
FAILED=0

need_root() { [ "$(id -u)" = 0 ] || stop "this step runs as root (it is started by run.sh through container exec)"; }
exists() { [ -e "$1" ] || [ -L "$1" ]; }

# say_command COMMAND: writes the exact command a step is about to run, as root would type it in the container. run.sh
# copies these lines into the result, so that a failure can be repeated by hand in a kept container (--keep).
say_command() { echo "CI-LINUX-COMMAND $*"; }
# say_skip REASON: what the step was to test did not run, although its command passed. The driver records SKIP, not PASS.
say_skip() { echo "CI-LINUX-SKIP $*"; }
# usher_rt_skips LOG: the reasons with which a test of crates/p-usher/tests/linux_rt.rs said that it did not run
# ("SKIPPED: <reason>", before its strict switch "skipped: <reason>"). The step does not set PUSHER_TESTS_STRICT, so this is
# how its skip is seen.
usher_rt_skips() { sed -n -e 's/^SKIPPED: //p' -e 's/^skipped: //p' "$1" 2>/dev/null; }

# tests_passed LOG: the number of tests cargo says passed, summed over the "test result: ok. N passed" lines; 0 if there are none.
tests_passed() { cat "$1" 2>/dev/null | awk '/^test result: ok\./ { n += $4 } END { print n + 0 }'; }
# test_ok LOG NAME: true if the log says the test NAME ran and passed.
test_ok() { grep -qx "test $2 \.\.\. ok" "$1" 2>/dev/null; }

# as_builder COMMAND: as the builder in a login shell, so that cargo is on the PATH as /etc/profile.d puts it.
as_builder() { su - "$BUILDER" -c "$1"; }

# The release build never uses the build cache. fresh_package_dirs OWNER: PACKAGE_TARGET and PACKAGE_DIR removed and made
# again, empty, for OWNER. package_command: what OWNER runs in the checkout, with CARGO_TARGET_DIR set over the profile's.
fresh_package_dirs() {
  rm -rf "$PACKAGE_TARGET" "$PACKAGE_DIR" || return 1
  install -d -o "$1" -m 0755 "$PACKAGE_TARGET" "$PACKAGE_DIR"
}
package_command() {
  echo "cd $CHECKOUT && env CARGO_TERM_COLOR=never CARGO_TARGET_DIR=$PACKAGE_TARGET sh ci/package/package.sh --offline --out $PACKAGE_DIR"
}

# show_output RC OUTPUT: the whole of what a call printed and its exit code, indented, so that the cause is on the screen.
show_output() {
  echo "    exit code: $1"
  if [ -n "$2" ]; then printf '%s\n' "$2" | sed 's/^/    | /'; else echo "    | (it printed nothing)"; fi
}
# must RC OUTPUT WHAT: a call the rest depends on: stops with the whole output and the exit code unless RC is 0.
must() { [ "$1" = 0 ] || { echo "STOP: $3 failed"; show_output "$1" "$2"; exit 2; }; }
