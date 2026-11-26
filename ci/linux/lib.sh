#!/bin/sh
# Helpers of run.sh (the driver on the Mac). Sourced (`. "$HERE/lib.sh"`), never run. It only defines things; it changes
# nothing when sourced. Everything in here runs without the `container` tool and is exercised by tests/run-tests.sh.
# Needs POSIX sh and: git, grep, sed, awk, tail, cksum, wc, tr.

# The line every step inside the container ends with (inside/step.sh prints it): the step's name and its exit code.
# The driver reads the result of a step from this line, not from the exit code of `container exec`.
RESULT_MARK=CI-LINUX-RESULT

# stop: a precondition is missing or a step that the rest depends on failed; nothing after this is meaningful. Exit code 2,
# so that "could not run" is told from "ran and a step failed" (1).
stop() { echo "STOP: $*" >&2; exit 2; }

# show_file HOW FILE: the whole of what a step printed and how it ended ("exit code 3", or why there is no exit code),
# indented, so that the cause is on the screen. Never an empty reason: a step that printed nothing is said to have.
show_file() {
  echo "    ended with: $1"
  if [ -s "$2" ]; then sed 's/^/    | /' "$2"; else echo "    | (it printed nothing)"; fi
}

# result_rc LOG NAME: prints the exit code the step NAME reported, taken from the LAST non-empty line of LOG, which must be
# exactly `CI-LINUX-RESULT step=NAME rc=<number>`. Returns 1 (and prints nothing) if that line is not the last one: a step
# whose output ends otherwise did not finish, whatever `container exec` said.
result_rc() {
  [ -f "$1" ] || return 1
  last=$(grep -v '^[[:space:]]*$' "$1" | tail -n 1 | tr -d '\r')
  case "$last" in
    "$RESULT_MARK step=$2 rc="*) ;;
    *) return 1 ;;
  esac
  rc=${last#"$RESULT_MARK step=$2 rc="}
  case "$rc" in ''|*[!0-9]*) return 1 ;; esac
  printf '%s\n' "$rc"
}

# skipped_lines LOG: the lines of a test log that say SKIPPED (a test that did not run), with their line numbers. The strict
# switches turn every SKIPPED that has one into a failure; what is left has no switch, and the summary names it.
skipped_lines() { grep -n 'SKIPPED' "$1" 2>/dev/null; }

# valid_rust_version V: three numbers with dots (1.97.0). A channel name (stable) is refused: it would not name one toolchain.
valid_rust_version() {
  case "$1" in ''|*[!0-9.]*|.*|*.|*..*) return 1 ;; esac
  [ "$(printf '%s' "$1" | tr -cd '.' | wc -c | tr -d ' ')" = 2 ]
}
# valid_count N: a whole number above zero.
valid_count() { case "$1" in ''|*[!0-9]*|0*) return 1 ;; esac; return 0; }
# valid_size S: a whole number above zero with an optional unit letter (8g, 60G, 2048M), as the tool's --memory and -s take.
valid_size() {
  case "$1" in
    *[KMGTkmgt]) valid_count "${1%?}" ;;
    *) valid_count "$1" ;;
  esac
}

# image_tag RUST_VERSION CONTAINERFILE: the image's name. It carries the Rust version and a checksum of the Containerfile, so
# that an image built from another Containerfile or for another toolchain never has this name.
image_tag() {
  sum=$(cksum < "$2" | awk '{print $1}') || return 1
  case "$sum" in ''|*[!0-9]*) return 1 ;; esac
  printf 'procession-linux-ci:rust-%s-c%s\n' "$1" "$sum"
}

# checkout_state CHECKOUT: sets TOP (the top of the work tree), COMMIT (the full commit of HEAD), DIRTY (the number of tracked
# files that differ from HEAD) and UNTRACKED (the number of untracked files that are not ignored). Reads only.
checkout_state() {
  TOP=$(git -C "$1" rev-parse --show-toplevel 2>/dev/null) || return 1
  COMMIT=$(git -C "$1" rev-parse --verify HEAD 2>/dev/null) || return 1
  case "$COMMIT" in ''|*[!0-9a-f]*) return 1 ;; esac
  # (grep -c prints 0 and exits 1 when it counts nothing: that is a count, not a failure.)
  DIRTY=$(git -C "$1" status --porcelain --untracked-files=no | grep -c .) || :
  UNTRACKED=$(git -C "$1" ls-files --others --exclude-standard | grep -c .) || :
  case "$DIRTY$UNTRACKED" in ''|*[!0-9]*) return 1 ;; esac
  return 0
}

# stage_bundle CHECKOUT FILE: writes HEAD of the checkout, with its history, as a git bundle to FILE. The checkout is only
# read. This is how the checkout gets into the container: as a commit, never as files, so target/ and everything else that is
# not committed stays out, and the clone inside has a real .git directory (a linked work tree has a .git FILE, which the
# workspace's scripts refuse).
stage_bundle() {
  git -C "$1" bundle create "$2" HEAD >/dev/null 2>&1 || return 1
  [ -s "$2" ]
}

# The steps that run inside the container, in the order of a full run. `--only STEP` takes one of these. `package` is in a
# full run only with --package.
INSIDE_STEPS="prepare fetch test-umask-022 test-umask-002 test-umask-077 clippy clippy-sets pact-guard probe-test-verbs player-service reserve-engine admin-check admin-undo syslog stage-a1 stage-a2 stage-a3 stage-a-undo usher-linux-rt package collect"
# step_script STEP: the script of inside/ and its arguments for that step, as words (none has a space). Returns 1 for a name
# that is not a step. prepare takes the commit and the Rust version from COMMIT and RUST. This is the one place that says
# which script a step is; the full run, `--only` and the record of commands all read it.
step_script() {
  case "$1" in
    prepare) echo "prepare.sh ${COMMIT:-} ${RUST:-}" ;;
    fetch|clippy|clippy-sets|pact-guard|probe-test-verbs|player-service|reserve-engine) echo "user-step.sh $1" ;;
    test-umask-022|test-umask-002|test-umask-077) echo "user-step.sh test ${1#test-umask-}" ;;
    admin-check|admin-undo|syslog|stage-a1|stage-a2|stage-a3|stage-a-undo|usher-linux-rt|package|collect) echo "root-step.sh $1" ;;
    *) return 1 ;;
  esac
}
# The line with which a step inside says the exact command it ran (inside/common.sh, say_command), so that it can be
# repeated by hand in a kept container. commands_of LOG: those commands, one per line.
COMMAND_MARK=CI-LINUX-COMMAND
commands_of() { sed -n "s/^$COMMAND_MARK //p" "$1" 2>/dev/null; }
# The line with which a step inside says that what it was to test did not run although the command passed (inside/common.sh,
# say_skip). skip_reason LOG: the first such reason; empty if the step skipped nothing.
SKIP_MARK=CI-LINUX-SKIP
skip_reason() { sed -n "s/^$SKIP_MARK //p" "$1" 2>/dev/null | head -n 1; }

# -- the record of the steps: one line per step, NAME<TAB>STATUS<TAB>RC<TAB>LOG -------------------------------------------
# STATUS is PASS, SKIP, FAIL or NOT-RUN. RC is the step's own exit code, or the reason there is none (for SKIP: why).
record_step() { printf '%s\t%s\t%s\t%s\n' "$2" "$3" "$4" "$5" >> "$1"; }
# status_of TABLE NAME: the status recorded for a step; empty if it has none.
status_of() { awk -F '\t' -v n="$2" '$1==n { print $2 }' "$1" | tail -n 1; }
# all_passed TABLE EXPECTED...: true only if every EXPECTED step has a line and every line says PASS. A step that is missing
# from the table counts as not passed (a run that was cut short is not a pass).
all_passed() {
  table=$1; shift
  [ -f "$table" ] || return 1
  for name in "$@"; do
    [ "$(status_of "$table" "$name")" = PASS ] || return 1
  done
  ! awk -F '\t' '$2!="PASS" { found=1 } END { exit found?0:1 }' "$table"
}
# only_skipped TABLE EXPECTED...: true if every EXPECTED step has a line, every line says PASS or SKIP, and one says SKIP.
only_skipped() {
  table=$1; shift
  [ -f "$table" ] || return 1
  for name in "$@"; do
    case "$(status_of "$table" "$name")" in PASS|SKIP) ;; *) return 1 ;; esac
  done
  awk -F '\t' '$2!="PASS" && $2!="SKIP" { other=1 } $2=="SKIP" { skip=1 } END { exit (skip && !other)?0:1 }' "$table"
}
# print_steps TABLE: the table as text, for the result file and the screen.
print_steps() {
  awk -F '\t' '{ printf "%-8s %-18s %s\n", $2, $1, ($2=="PASS" ? "" : "(" $3 ")") }' "$1"
}
