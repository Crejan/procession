#!/bin/sh
# A STAND-IN for Apple's `container` tool, for tests/run-tests.sh only. It runs no container and no Linux. It lets run.sh's own
# flow be exercised on the Mac without the tool: which steps run after which, what is recorded, what the exit code is, what is
# deleted. IT PROVES NOTHING ABOUT THE REAL TOOL: not its flags, not its exit codes, not what `cp` does with a path.
#
# It keeps its state in the directory $FAKE_STATE (the test makes it) and writes every call to $FAKE_STATE/calls.
# What the test can ask of it, through the environment:
#   FAKE_FAIL_STEP=name      the step of that name reports exit code 3 (a host step: the command itself exits 3)
#   FAKE_NO_RESULT=name      the step of that name prints output without a result line (as if exec was cut off)
#   FAKE_SKIPPED=name        the step of that name prints a SKIPPED line and passes
#   FAKE_SKIP_STEP=name      the step of that name says, with the skip line, that its tests did not run
#   FAKE_STATUS_DOWN=1       `system status` fails (the services are not started)
set -u
: "${FAKE_STATE:?the test sets FAKE_STATE}"
printf '%s\n' "$*" >> "$FAKE_STATE/calls"
is() { [ "${1:-}" = "$2" ]; }

case "${1:-}" in
  --version) echo "container CLI version 0.0.0 (the tests' stand-in)" ;;
  system)
    is "${2:-}" status || exit 64
    [ "${FAKE_STATUS_DOWN:-0}" = 1 ] && { echo "apiserver is not running"; exit 1; }
    echo "apiserver is running" ;;
  build)
    is "${FAKE_FAIL_STEP:-}" image && { echo "stand-in: the build fails"; exit 3; }
    echo "stand-in: built" ;;
  image) echo '{"stand-in": true}' ;;
  volume)
    case "${2:-}" in
      create) is "${FAKE_FAIL_STEP:-}" start && exit 3; : > "$FAKE_STATE/volume" ;;
      delete) [ -e "$FAKE_STATE/container" ] && { echo "stand-in: the volume is in use"; exit 1; }; rm -f "$FAKE_STATE/volume" ;;
      *) exit 64 ;;
    esac ;;
  run) : > "$FAKE_STATE/container" ;;
  cp)
    case "${2:-}" in
      *:/ci/results.tar)
        is "${FAKE_FAIL_STEP:-}" copy-out && exit 3
        echo packed > "${3:?}/results.tar" ;;
      *)
        is "${FAKE_FAIL_STEP:-}" copy-in && exit 3
        [ -f "${2:-}" ] || { echo "stand-in: no such file: ${2:-}"; exit 1; }
        cp "$2" "$FAKE_STATE/in.tar" ;;
    esac ;;
  exec)
    # exec NAME sh -c '...unpack...'            -> the step is unpack
    # exec NAME sh /ci/inside/step.sh STEP ...  -> the step is STEP
    if is "${3:-}" sh && is "${4:-}" -c; then name=unpack; else name=${5:?stand-in: an exec it does not know}; fi
    echo "stand-in: $*"
    is "$name" unpack || echo "CI-LINUX-COMMAND the stand-in's command of $name"
    is "$name" prepare && { echo "FACT kernel=Linux 0.0-stand-in"; echo "FACT architecture=aarch64"; }
    is "${FAKE_SKIPPED:-}" "$name" && echo "SKIPPED: the stand-in says a test did not run"
    is "${FAKE_SKIP_STEP:-}" "$name" && echo "CI-LINUX-SKIP the stand-in's tests skipped themselves"
    is "${FAKE_NO_RESULT:-}" "$name" && exit 0
    if is "${FAKE_FAIL_STEP:-}" "$name"; then rc=3; else rc=0; fi
    echo
    echo "CI-LINUX-RESULT step=$name rc=$rc"
    # The exit code of exec is deliberately NOT the step's: run.sh must take the result from the line, not from this.
    exit 0 ;;
  delete) rm -f "$FAKE_STATE/container" ;;
  *) echo "stand-in: unknown call: $*"; exit 64 ;;
esac
