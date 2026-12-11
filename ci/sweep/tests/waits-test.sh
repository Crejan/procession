#!/bin/sh
# Tests of ci/sweep/waits.py (a_test_waits_for_an_event_or_moves_its_own_clock_never_for_the_machine) on small trees of
# their own. From the repository root:
#   sh ci/sweep/tests/waits-test.sh
HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
CHECK=$HERE/../waits.py
T=$(mktemp -d "${TMPDIR:-/tmp}/waits-test.XXXXXX") || exit 2
trap 'rm -rf "${T:?}"' EXIT
failed=0
TAB=$(printf '\t')
# The planted words are put together here, so that the check does not find them in this file.
S=sleep
G=HANG_GUARD

# tree: a new, empty tree with an empty list.
tree() {
  rm -rf "${T:?}/tree"
  mkdir -p "$T/tree/ci/sweep" "$T/tree/ci/x/tests" "$T/tree/ci/x/hand-test" "$T/tree/crates/c/src" "$T/tree/crates/c/tests"
  : > "$T/tree/ci/sweep/waits.list"
}
# list FIELD FIELD FIELD FIELD FIELD: one line of the tree's list.
list() { echo "$1$TAB$2$TAB$3$TAB$4$TAB$5" >> "$T/tree/ci/sweep/waits.list"; }
# judge WANT-EXIT TEXT [OPTION]: runs the check on the tree; TEXT is in what it prints.
judge() {
  python3 "$CHECK" --root "$T/tree" $3 > "$T/out" 2>&1
  rc=$?
  [ "$rc" = "$1" ] && grep -qF -- "$2" "$T/out" && return
  echo "FAIL $name: exit $rc, wanted $1 and: $2"
  sed 's/^/  | /' "$T/out"
  failed=1
}

name=a_planted_wait_is_found_and_its_place_named
tree
printf 'serve &\n%s 5\n' "$S" > "$T/tree/ci/x/tests/a-test.sh"
judge 1 "FAIL unlisted wait ($S) ci/x/tests/a-test.sh:2 in -: $S 5"
tree
printf '#[test]\nfn late() {\n    std::thread::%s(std::time::Duration::from_secs(1));\n}\n' "$S" > "$T/tree/crates/c/tests/t.rs"
judge 1 "FAIL unlisted wait ($S) crates/c/tests/t.rs:3 in late:"
tree
printf 'pub fn run() {\n    std::thread::%s(PAUSE);\n}\n#[cfg(test)]\nmod tests {\n    fn t() {\n        rx.recv_timeout(SOON);\n    }\n}\n' "$S" \
  > "$T/tree/crates/c/src/lib.rs"
judge 1 "FAIL unlisted wait (timed-wait) crates/c/src/lib.rs:7 in t:"
judge 1 "red: 1 waits"

name=a_wait_inside_a_stand_in_program_is_found_however_its_command_starts
# rust BODY: a tree whose only test has BODY as its third line.
rust() {
  tree
  printf '#[test]\nfn t() {\n    %s\n}\n' "$1" > "$T/tree/crates/c/tests/t.rs"
}
found="FAIL unlisted wait ($S) crates/c/tests/t.rs:3 in t:"
rust "run(\"echo ready\\n$S 600\");"            # after an escaped newline
judge 1 "$found"
rust "run(\"true;\\t$S 600\");"                 # after an escaped tab
judge 1 "$found"
rust "run(r#\"printf 'a\\n$S 600' > x\"#);"     # a raw string that a printf unfolds
judge 1 "$found"
rust "sh.args([\"-c\", \"$S 600\"]);"           # a second string literal of the line
judge 1 "$found"
rust "run(&format!(\"$S {secs}\"));"            # the length is filled in
judge 1 "$found"
rust "run(\"X=1 $S 600\");"
judge 1 "$found"
rust "run(\"env $S 600\");"
judge 1 "$found"
rust "run(\"import time\\ntime.$S(5)\");"       # Python in a string
judge 1 "$found"
tree
printf 'printf "#!/bin/sh\\n%s 600\\n" > stand-in\n' "$S" > "$T/tree/ci/x/tests/a-test.sh"
judge 1 "FAIL unlisted wait ($S) ci/x/tests/a-test.sh:1"
tree
printf 'STAND_IN = "#!/bin/sh\\n%s 600\\n"\n' "$S" > "$T/tree/ci/x/tests/test_a.py"
judge 1 "FAIL unlisted wait ($S) ci/x/tests/test_a.py:1"

name=a_listed_wait_passes_and_stays_listed_when_lines_move
tree
printf '%s 5\n' "$S" > "$T/tree/ci/x/tests/a-test.sh"
list ci/x/tests/a-test.sh - "$S" "$S 5" "the reason"
judge 0 "green: 1 waits, 1 listed one by one"
printf '# a line more above it\n\n  %s   5\n' "$S" > "$T/tree/ci/x/tests/a-test.sh"
judge 0 green

name=a_listed_wait_that_is_gone_fails
printf 'true\n' > "$T/tree/ci/x/tests/a-test.sh"
judge 1 "FAIL listed, not there: ci/sweep/waits.list:1: ci/x/tests/a-test.sh"

name=one_list_line_covers_one_wait
tree
printf '%s 5\n%s 5\n' "$S" "$S" > "$T/tree/ci/x/tests/a-test.sh"
list ci/x/tests/a-test.sh - "$S" "$S 5" "the reason"
judge 1 "FAIL unlisted wait ($S) ci/x/tests/a-test.sh:2"

name=the_hang_guard_needs_no_line_and_a_crate_has_one
tree
printf '#[test]\nfn t() {\n    rx.recv_timeout(%s);\n}\n' "$G" > "$T/tree/crates/c/tests/t.rs"
printf '%s "$%s"\n' "$S" "$G" > "$T/tree/ci/x/tests/a-test.sh"
judge 0 "green: 0 waits"
printf 'const %s: u64 = 1;\n' "$G" > "$T/tree/crates/c/tests/a.rs"
printf 'const %s: u64 = 2;\n' "$G" > "$T/tree/crates/c/tests/b.rs"
judge 1 "FAIL crates/c has 2 definitions of $G in Rust"

name=an_owed_file_passes_and_is_refused_at_a_candidate
tree
printf '%s 5\n%s 6\n' "$S" "$S" > "$T/tree/ci/x/tests/a-test.sh"
list ci/x/tests/a-test.sh '*' owed '*' "the next part"
judge 0 "1 files owed"
judge 1 "FAIL owed at a candidate: ci/sweep/waits.list:1: ci/x/tests/a-test.sh (the next part)" --candidate

name=only_a_file_a_person_runs_is_listed_as_a_whole
tree
printf '%s 5\n' "$S" > "$T/tree/ci/x/hand-test/a-run.sh"
list ci/x/hand-test/a-run.sh '*' hand '*' "a person waits"
judge 0 "1 files run by hand" --candidate
list ci/x/tests/a-test.sh '*' hand '*' "a person waits"
judge 2 "FAIL ci/sweep/waits.list:2: a hand line takes only"

[ "$failed" = 0 ] && echo "waits-test: all passed"
exit $failed
