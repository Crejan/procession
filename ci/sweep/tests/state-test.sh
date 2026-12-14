#!/bin/sh
# Tests of ci/sweep/state.py (a_test_on_a_persons_mac_reaches_only_state_of_its_own) on small trees of their own: a test that
# can reach the person's state is refused, and the same test with its state named, or listed with its reason, is not. From
# the repository root:
#   sh ci/sweep/tests/state-test.sh
HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
CHECK=$HERE/../state.py
T=$(mktemp -d "${TMPDIR:-/tmp}/state-test.XXXXXX") || exit 2
trap 'rm -rf "${T:?}"' EXIT
failed=0
TAB=$(printf '\t')
# The planted words are put together here, so that the check does not find them in this file.
SEC=sec
SEC=${SEC}urity
LOG=log
LOG=${LOG}ger
SYSLOG=Sys
SYSLOG=${SYSLOG}log::new
KILL=pk
KILL=${KILL}ill
SSHD=ss
SSHD=${SSHD}hd
PAT=Paths
PAT=${PAT}::resolve
KEY=SecItem
KEY=${KEY}Add
H=HO
H=${H}ME
GCG=GIT_CONFIG
GCG=${GCG}_GLOBAL

# tree: a new tree with an empty list, and a sweep.sh that isolates git as the real one does.
tree() {
  rm -rf "${T:?}/tree"
  mkdir -p "$T/tree/ci/sweep" "$T/tree/ci/x/tests" "$T/tree/crates/c/src" "$T/tree/crates/c/tests"
  : > "$T/tree/ci/sweep/state.list"
  printf '%s=/dev/null GIT_CONFIG_NOSYSTEM=1\nexport %s GIT_CONFIG_NOSYSTEM\n' "$GCG" "$GCG" > "$T/tree/ci/sweep/sweep.sh"
}
# list FIELD FIELD FIELD FIELD FIELD: one line of the tree's list.
list() { echo "$1$TAB$2$TAB$3$TAB$4$TAB$5" >> "$T/tree/ci/sweep/state.list"; }
# judge WANT-EXIT TEXT [OPTION]: runs the check on the tree; TEXT is in what it prints.
judge() {
  python3 "$CHECK" --root "$T/tree" $3 > "$T/out" 2>&1
  rc=$?
  [ "$rc" = "$1" ] && grep -qF -- "$2" "$T/out" && return
  echo "FAIL $name: exit $rc, wanted $1 and: $2"
  sed 's/^/  | /' "$T/out"
  failed=1
}
# rust BODY: a tree whose only test has BODY as its third line.
rust() {
  tree
  printf '#[test]\nfn t() {\n    %s\n}\n' "$1" > "$T/tree/crates/c/tests/t.rs"
}
# script BODY: a tree whose only test script has BODY as its second line.
script() {
  tree
  printf 'set -u\n%s\n' "$1" > "$T/tree/ci/x/tests/a-test.sh"
}

name=a_clean_tree_is_green
tree
judge 0 "green: 0 places"

name=a_test_that_takes_a_place_the_product_fixes_is_refused_and_named
rust "let paths = $PAT(None, None);"
judge 1 "FAIL unlisted place (fixed-place) crates/c/tests/t.rs:3 in t:"
rust "let site = Targets::of_this_system();"
judge 1 "FAIL unlisted place (fixed-place) crates/c/tests/t.rs:3 in t:"
rust 'let home = std::env::var_os("HOME");'
judge 1 "FAIL unlisted place (fixed-place) crates/c/tests/t.rs:3 in t:"
rust "let home = dirs::home_dir();"
judge 1 "FAIL unlisted place (fixed-place) crates/c/tests/t.rs:3 in t:"
tree
printf 'pub fn run() {\n    let p = %s(None, None);\n}\n#[cfg(test)]\nmod tests {\n    fn t() {\n        let q = %s(None, None);\n    }\n}\n' \
  "$PAT" "$PAT" > "$T/tree/crates/c/src/lib.rs"
judge 1 "FAIL unlisted place (fixed-place) crates/c/src/lib.rs:7 in t:"
judge 1 "red: 1 places"

name=a_system_tool_and_a_daemon_started_for_real_are_refused
rust "std::process::Command::new(\"$SEC\").arg(\"find-identity\").status();"
judge 1 "FAIL unlisted place (system-tool) crates/c/tests/t.rs:3 in t:"
rust "let d = [\"/usr/sbin/$SSHD\", \"/usr/bin/$SSHD\"];"
judge 1 "FAIL unlisted place (daemon) crates/c/tests/t.rs:3 in t:"
script "/usr/bin/$SEC find-identity -v"
judge 1 "FAIL unlisted place (system-tool) ci/x/tests/a-test.sh:2"
script "\$T/bin/$SEC find-identity -v"
judge 0 "green: 0 places"

name=a_line_written_to_the_system_log_is_refused
rust "std::process::Command::new(\"/usr/bin/$LOG\").arg(\"a line\").status();"
judge 1 "FAIL unlisted place (system-tool) crates/c/tests/t.rs:3 in t:"
rust "let sink = $SYSLOG(\"probe\", \"auth.info\");"
judge 1 "FAIL unlisted place (system-tool) crates/c/tests/t.rs:3 in t:"
script "/usr/bin/$LOG -t x line"
judge 1 "FAIL unlisted place (system-tool) ci/x/tests/a-test.sh:2"
script "\$T/bin/$LOG -t x line"
judge 0 "green: 0 places"

name=a_kill_by_a_name_is_refused_and_a_kill_by_this_runs_directory_is_not
script "$KILL -f pledge"
judge 1 "FAIL unlisted place (kill-by-name) ci/x/tests/a-test.sh:2"
script "$KILL -f \"\$T/work/\""
judge 0 "green: 0 places"

name=a_program_of_the_workspace_started_without_its_state_is_refused
rust 'let p = std::process::Command::new(env!("CARGO_BIN_EXE_pledge"));'
judge 1 "FAIL unlisted place (binary-state) crates/c/tests/t.rs:3 in t:"
tree
printf '#[test]\nfn t() {\n    let p = std::process::Command::new(env!("CARGO_BIN_EXE_pledge"));\n    p.args(["--state-dir", "--socket-dir"]);\n}\n' \
  > "$T/tree/crates/c/tests/t.rs"
judge 0 "green: 0 places"
tree
printf '// the binary: CARGO_BIN_EXE_pledge\n#[test]\nfn t() {\n    let p = std::path::Path::new(env!("CARGO_BIN_EXE_pledge"));\n}\n' \
  > "$T/tree/crates/c/tests/t.rs"
judge 0 "green: 0 places"

name=a_script_that_reads_the_persons_home_is_refused_unless_it_gives_itself_a_home
script "ls \"\$$H/Library/Application Support/pledge\""
judge 1 "FAIL unlisted place (fixed-place) ci/x/tests/a-test.sh:2"
script "$H=\$T/home
ls \"\$$H/Library/Application Support/pledge\""
judge 0 "green: 0 places"

name=a_swift_test_that_calls_the_keychain_is_refused
tree
mkdir -p "$T/tree/crates/c/tests"
printf 'func t() {\n    let s = %s(query, nil)\n}\n' "$KEY" > "$T/tree/crates/c/tests/K.swift"
judge 1 "FAIL unlisted place (swift-keychain) crates/c/tests/K.swift:2 in t:"

name=a_test_that_gives_git_its_configuration_back_is_refused
script "unset $GCG"
judge 1 "FAIL unlisted place (git-config) ci/x/tests/a-test.sh:2"
script "$GCG=\$T/gitconfig git commit"
judge 1 "FAIL unlisted place (git-config) ci/x/tests/a-test.sh:2"
script "$GCG=/dev/null git commit"
judge 0 "green: 0 places"

name=a_sweep_that_does_not_isolate_git_is_refused
tree
printf 'true\n' > "$T/tree/ci/sweep/sweep.sh"
judge 1 "FAIL ci/sweep/sweep.sh does not export $GCG=/dev/null"
printf '%s=/dev/null GIT_CONFIG_NOSYSTEM=1\n' "$GCG" > "$T/tree/ci/sweep/sweep.sh"
judge 1 "FAIL ci/sweep/sweep.sh does not export"

name=a_listed_place_passes_and_stays_listed_when_lines_move
script "$KILL -f pledge"
list ci/x/tests/a-test.sh - kill-by-name "$KILL -f pledge" "the reason"
judge 0 "green: 1 places, 1 listed one by one"
printf '# a line more above it\n\n  %s   -f   pledge\n' "$KILL" > "$T/tree/ci/x/tests/a-test.sh"
judge 0 green

name=a_listed_place_that_is_gone_fails
printf 'true\n' > "$T/tree/ci/x/tests/a-test.sh"
judge 1 "FAIL listed, not there: ci/sweep/state.list:1: ci/x/tests/a-test.sh"

name=one_list_line_covers_one_place
script "$KILL -f pledge
$KILL -f pledge"
list ci/x/tests/a-test.sh - kill-by-name "$KILL -f pledge" "the reason"
judge 1 "FAIL unlisted place (kill-by-name) ci/x/tests/a-test.sh:3"

name=an_owed_file_passes_and_is_refused_at_a_candidate
script "$KILL -f pledge"
list ci/x/tests/a-test.sh '*' owed '*' "the next part"
judge 0 "1 files owed"
judge 1 "FAIL owed at a candidate: ci/sweep/state.list:1: ci/x/tests/a-test.sh (the next part)" --candidate

name=a_list_line_with_an_unknown_kind_cannot_be_read
list ci/x/tests/a-test.sh - nonsense "x" "the reason"
judge 2 "FAIL ci/sweep/state.list:2: unknown kind nonsense"

[ "$failed" = 0 ] && echo "state-test: all passed"
exit $failed
