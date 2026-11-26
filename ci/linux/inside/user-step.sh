#!/bin/sh
# The steps that run as the builder (not root), in the checkout:
#   sh /ci/inside/user-step.sh fetch            cargo fetch --locked: the only step that uses the network
#   sh /ci/inside/user-step.sh test UMASK       the workspace's tests under umask 022, 002 or 077, strict switches on
#   sh /ci/inside/user-step.sh clippy           clippy over every target, warnings are errors
#   sh /ci/inside/user-step.sh clippy-sets      crates/p-act/proposals/clippy-sets.sh: clippy per feature set of ci/clippy-sets.txt
#   sh /ci/inside/user-step.sh pact-guard       p-act with pact-tls,toml,guard-preserve-order, strict switches on
#   sh /ci/inside/user-step.sh probe-test-verbs p-robe with test-verbs, strict switches on
#   sh /ci/inside/user-step.sh player-service   p-layer with service-tests (player service and its tests), strict switches on
#   sh /ci/inside/user-step.sh reserve-engine   p-reserve-core with testing, p-reserve with engine-tests (the engine's tests), strict switches on
# Entered as root (container exec), run through `su - builder -c` so that the environment is a login shell's. The exit code
# is the command's. Prints the command before running it, so that the log says what ran.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/common.sh"
WHICH=${1:?usage: sh user-step.sh fetch|test UMASK|clippy|pact-guard|probe-test-verbs|player-service|reserve-engine}

# -- preconditions ------------------------------------------------------------------------------------------------------
need_root
[ -d "$CHECKOUT/.git" ] || stop "$CHECKOUT is not a checkout: the prepare step has not passed"
OWNER=$(stat -c %U "$CHECKOUT" 2>/dev/null)
[ "$OWNER" = "$BUILDER" ] || stop "the checkout belongs to ${OWNER:-nobody known}, not to $BUILDER"

# No colour codes in a log that is read as a file.
PLAIN="CARGO_TERM_COLOR=never"
case "$WHICH" in
  fetch)
    # --locked: Cargo.lock decides, with its checksums; if it would have to change, this fails instead of changing it.
    COMMAND="env $PLAIN cargo fetch --locked"
    ;;
  test)
    MASK=${2:?usage: sh user-step.sh test 022|002|077}
    case "$MASK" in 022|002|077) ;; *) stop "the umask must be 022, 002 or 077, not $MASK" ;; esac
    # --show-output: what a passing test printed is in the log too, so that a SKIPPED line of a test without a strict switch
    # can be seen (run.sh lists every such line in the result).
    COMMAND="umask $MASK && echo \"umask in effect: \$(umask)\" && env $PLAIN $STRICT_ENV cargo test --workspace --offline --no-fail-fast -- --show-output"
    ;;
  clippy)
    COMMAND="env $PLAIN cargo clippy --workspace --all-targets --offline -- -D warnings"
    ;;
  clippy-sets)
    # Clippy for each feature set on its own: the workspace run above unifies features and hides what shows with one set
    # only. The list of sets is the workspace's ci/clippy-sets.txt, which the sweep reads too: it is not repeated here.
    # (That script stops at the first set that fails, so a failure names one set and says nothing of those after it.)
    SETS=crates/p-act/proposals/clippy-sets.sh
    [ -f "$CHECKOUT/$SETS" ] || stop "$CHECKOUT/$SETS is not in the checkout: it runs the feature sets"
    [ -f "$CHECKOUT/ci/clippy-sets.txt" ] || stop "$CHECKOUT/ci/clippy-sets.txt is not in the checkout: the list of feature sets is there"
    COMMAND="env $PLAIN sh $SETS"
    ;;
  pact-guard)
    COMMAND="env $PLAIN $STRICT_ENV cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order -- --show-output"
    ;;
  probe-test-verbs)
    COMMAND="env $PLAIN $STRICT_ENV cargo test -p p-robe --offline --features test-verbs --no-fail-fast -- --show-output"
    ;;
  player-service)
    # The feature no workspace build turns on: the service, and its tests against a scripted broker and the daemon's code.
    COMMAND="env $PLAIN $STRICT_ENV cargo test -p p-layer --offline --features service-tests --no-fail-fast -- --show-output"
    ;;
  reserve-engine)
    # The features no workspace build turns on: the repository engine on rustic_core, its tests against repositories that
    # rustic_core and restic wrote, and preserve's verbs as processes against one.
    COMMAND="env $PLAIN $STRICT_ENV cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output"
    ;;
  *) stop "unknown step: $WHICH (fetch, test UMASK, clippy, clippy-sets, pact-guard, probe-test-verbs, player-service, reserve-engine)" ;;
esac

echo "as $BUILDER, in $CHECKOUT:"
echo "  $COMMAND"
# The same, as root types it in the container (the command has double quotes of its own, so the outer ones are single).
say_command "su - $BUILDER -c 'cd $CHECKOUT && $COMMAND'"
as_builder "cd '$CHECKOUT' && $COMMAND"
RC=$?
echo "exit code of the command: $RC"
exit "$RC"
