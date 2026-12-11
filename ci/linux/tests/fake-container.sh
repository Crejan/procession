#!/bin/sh
# A STAND-IN for Apple's `container` tool, for tests/run-tests.sh only. It runs no container and no Linux. It lets run.sh's own
# flow be exercised on the Mac without the tool: which steps run after which, what is recorded, what the exit code is, what is
# deleted. IT PROVES NOTHING ABOUT THE REAL TOOL: not its flags, not its exit codes, not what `cp` does with a path.
#
# It keeps its state in the directory $FAKE_STATE (the test makes it) and writes every call to $FAKE_STATE/calls:
# volumes/NAME (a volume; volumes/NAME/prepared once a step prepare ran on it), containers/NAME (a container, holding the name
# of its volume), in.tar (what was copied in), free-kib (what the df stand-in of the tests reports).
# What the test can ask of it, through the environment:
#   FAKE_FAIL_STEP=name      the step of that name reports exit code 3 (a host step: the command itself exits 3)
#   FAKE_NO_RESULT=name      the step of that name prints output without a result line (as if exec was cut off)
#   FAKE_SKIPPED=name        the step of that name prints a SKIPPED line and passes
#   FAKE_SKIP_STEP=name      the step of that name says, with the skip line, that its tests did not run
#   FAKE_TIMEOUT=name        the step of that name ends as inside/step.sh ends a step it stopped at its limit
#   FAKE_HANG=name           the step of that name never ends (its pid is in $FAKE_STATE/hang.pid)
#   FAKE_LOW_AFTER=name      after the step of that name, the Mac has 5 GiB free
#   FAKE_STATUS_DOWN=1       `system status` fails (the services are not started)
#   FAKE_NO_DIGEST=1         `image inspect` prints no digest
#   FAKE_DIGEST=sha256:...   the digest `image inspect` prints (default: one of zeros)
set -u
: "${FAKE_STATE:?the test sets FAKE_STATE}"
printf '%s\n' "$*" >> "$FAKE_STATE/calls"
mkdir -p "$FAKE_STATE/volumes" "$FAKE_STATE/containers"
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
  image)
    if [ "${FAKE_NO_DIGEST:-0}" = 1 ]; then echo '[{"stand-in": true}]'
    else printf '[{"id": "%s", "stand-in": true}]\n' "${FAKE_DIGEST:-sha256:0000000000000000000000000000000000000000000000000000000000000000}"; fi ;;
  volume)
    case "${2:-}" in
      create)
        is "${FAKE_FAIL_STEP:-}" start && exit 3
        shift 2; v=
        while [ "$#" -gt 0 ]; do case "$1" in -s|--label) shift 2 ;; *) v=$1; shift ;; esac; done
        mkdir "$FAKE_STATE/volumes/${v:?}" || exit 1 ;;
      list) for v in "$FAKE_STATE"/volumes/*; do [ -d "$v" ] && echo "${v##*/}"; done; exit 0 ;;
      delete)
        v=${3:?}
        cat "$FAKE_STATE"/containers/* 2>/dev/null | grep -qxF "$v" && { echo "stand-in: the volume $v is in use"; exit 1; }
        [ -d "$FAKE_STATE/volumes/$v" ] || { echo "stand-in: no volume $v"; exit 1; }
        rm -rf "$FAKE_STATE/volumes/$v" ;;
      *) exit 64 ;;
    esac ;;
  run)
    shift; c='' v=''
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --name) c=$2; shift 2 ;;
        --volume) v=${2%%:*}; shift 2 ;;
        --cpus|--memory) shift 2 ;;
        *) shift ;;
      esac
    done
    [ -d "$FAKE_STATE/volumes/$v" ] || mkdir "$FAKE_STATE/volumes/$v"   # the tool makes a volume it does not know
    printf '%s\n' "$v" > "$FAKE_STATE/containers/${c:?}" ;;
  list) for c in "$FAKE_STATE"/containers/*; do [ -f "$c" ] && echo "${c##*/}"; done; exit 0 ;;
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
    # exec NAME sh -c '...unpack...'                            -> the step is unpack
    # exec NAME sh /ci/inside/step.sh --stop                    -> stops what runs
    # exec NAME sh /ci/inside/step.sh [--timeout N] STEP ...    -> the step is STEP
    c=${2:?}; shift 2
    if is "${1:-}" sh && is "${2:-}" -c; then name=unpack
    elif is "${3:-}" --stop; then echo "stand-in: stopped what runs in $c"; exit 0
    elif is "${3:-}" --timeout; then name=${5:?stand-in: an exec it does not know}; limit=$4
    else name=${3:?stand-in: an exec it does not know}; limit=0
    fi
    echo "stand-in: exec in $c: $*"
    # It waits at a pipe nobody writes to, so it never ends by itself: the test, or the run under test, ends it.
    if is "${FAKE_HANG:-}" "$name"; then
      [ -p "$FAKE_STATE/never" ] || mkfifo "$FAKE_STATE/never"
      echo "$$" > "$FAKE_STATE/hang.pid"; exec cat "$FAKE_STATE/never"
    fi
    is "$name" unpack || echo "CI-LINUX-COMMAND the stand-in's command of $name"
    if is "$name" prepare; then
      echo "FACT kernel=Linux 0.0-stand-in"; echo "FACT architecture=aarch64"
      v=$(cat "$FAKE_STATE/containers/$c" 2>/dev/null)
      case " $* " in
        *" cached "*)
          if [ -e "$FAKE_STATE/volumes/$v/prepared" ]; then echo "FACT cache=warm (made for this key)"; else echo "FACT cache=cold (the volume held no key)"; fi
          : > "$FAKE_STATE/volumes/$v/prepared" ;;
        *) echo "FACT cache=none (--fresh)" ;;
      esac
    fi
    is "${FAKE_SKIPPED:-}" "$name" && echo "SKIPPED: the stand-in says a test did not run"
    is "${FAKE_SKIP_STEP:-}" "$name" && echo "CI-LINUX-SKIP the stand-in's tests skipped themselves"
    is "${FAKE_LOW_AFTER:-}" "$name" && echo $((5 * 1048576)) > "$FAKE_STATE/free-kib"
    is "${FAKE_NO_RESULT:-}" "$name" && exit 0
    if is "${FAKE_FAIL_STEP:-}" "$name"; then rc=3; else rc=0; fi
    if is "${FAKE_TIMEOUT:-}" "$name"; then echo; echo "CI-LINUX-TIMEOUT step=$name limit=$limit"; rc=124; fi
    echo
    echo "CI-LINUX-RESULT step=$name rc=$rc"
    # The exit code of exec is deliberately NOT the step's: run.sh must take the result from the line, not from this.
    exit 0 ;;
  delete)
    shift; is "${1:-}" --force && shift
    rm -f "$FAKE_STATE/containers/${1:?}" ;;
  *) echo "stand-in: unknown call: $*"; exit 64 ;;
esac
