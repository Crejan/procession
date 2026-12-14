#!/bin/sh
# Tests of ci/sweep/shell-settings.py (a_test_script_sets_nothing_before_a_function_call) on small trees of their own. From
# the repository root:
#   sh ci/sweep/tests/shell-settings-test.sh
# A planted line is put together from pieces here (F is the function's name), so that the check does not find it in this file.
HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
CHECK=$HERE/../shell-settings.py
T=$(mktemp -d "${TMPDIR:-/tmp}/shell-settings-test.XXXXXX") || exit 2
trap 'rm -rf "${T:?}"' EXIT
failed=0
F=go

# tree: a new, empty tree.
tree() { rm -rf "${T:?}/tree"; mkdir -p "$T/tree/ci"; }
# put FILE LINE...: the lines are the file, under the tree.
put() { f=$1; shift; mkdir -p "$(dirname "$T/tree/$f")"; printf '%s\n' "$@" > "$T/tree/$f"; }
# judge WANT-EXIT [TEXT]: the check on the tree; TEXT, if there is one, is in what it prints.
judge() {
  GIT_CEILING_DIRECTORIES=$T python3 "$CHECK" --root "$T/tree" > "$T/out" 2>&1
  rc=$?
  [ "$rc" = "$1" ] && { [ -z "$2" ] || grep -qF -- "$2" "$T/out"; } && return
  echo "FAIL $name: exit $rc, wanted $1 and: $2"
  sed 's/^/  | /' "$T/out"
  failed=1
}
# refused LINE...: a script whose first line defines the function and whose others are LINEs is refused, and the check names
# the second line.
refused() {
  tree
  put ci/a-test.sh "$F() { :; }" "$@"
  judge 1 "FAIL ci/a-test.sh:2:"
}
# passes LINE...: the same script is let through.
passes() {
  tree
  put ci/a-test.sh "$F() { :; }" "$@"
  judge 0 green
}

name=a_setting_before_a_function_of_the_file_is_refused
refused "STUB=1 $F --x"
refused "A=1 B=\"b c\" C='d e' $F"
refused "  STUB=1 $F"

name=a_setting_is_found_wherever_a_command_can_begin
refused "true; STUB=1 $F"
refused "true && STUB=1 $F"
refused "false || STUB=1 $F"
refused "true | STUB=1 $F"
refused "{ STUB=1 $F; }"
refused "if STUB=1 $F; then :; fi"
refused "if true; then STUB=1 $F; fi"
refused "for i in 1; do STUB=1 $F; done"
refused "while STUB=1 $F; do :; done"
refused "! STUB=1 $F"
refused "case x in x) STUB=1 $F ;; esac"
refused "STUB=1 $F > out 2>&1"
refused "STUB=\$(date) $F"
refused "STUB=\"\$HOME/x y\" $F"

name=a_setting_on_a_continued_line_is_found_at_its_first_line
refused "STUB=1 \\" "$F --x"
tree
put ci/a-test.sh "$F() { :; }" "echo a" "STUB=1 \\" "  $F --x"
judge 1 "FAIL ci/a-test.sh:3:"

name=a_function_written_in_the_other_way_is_known
tree
put ci/a-test.sh "function $F { :; }" "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:2:"
tree
put ci/a-test.sh "$F ()" "{ :; }" "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:3:"

name=a_function_of_a_file_that_is_sourced_is_known
tree
put ci/lib.sh "$F() { :; }"
put ci/a-test.sh '. "$HERE/lib.sh"' "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:2:"
tree
put ci/base.sh "$F() { :; }"
put ci/lib.sh '. "$HERE/base.sh"'
put ci/a-test.sh '. "$HERE/lib.sh" || exit 2' "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:2:"
tree
put ci/lib.sh "$F() { :; }"
put ci/a-test.sh "STUB=1 $F"
judge 0 green

name=a_setting_before_a_program_is_let_through
passes "STUB=1 sh run.sh"
passes "PATH=/x ls"
passes "STUB=1 env"
passes "STUB=1 \"\$HERE/run.sh\" --x"
passes "STUB=1 ./$F"
passes "STUB=1 command $F"
passes "STUB=1 ${F}ner"
passes "echo STUB=1 $F"

name=the_subshell_form_and_a_setting_in_a_subshell_are_let_through
passes "with() { ( export \"\$1\"; shift; \"\$@\" ); }" "with STUB=1 $F --x"
passes "x=\$(STUB=1 $F)"
passes "( STUB=1 $F )"
passes "STUB=1"
passes "$F --x STUB=1"

name=a_comment_and_the_body_of_a_heredoc_are_let_through
passes "# STUB=1 $F --x"
passes "cat > x <<'EOF'" "STUB=1 $F --x" "EOF"
passes "cat > x <<-EOF" "STUB=1 $F --x" "	EOF"
tree
put ci/a-test.sh "$F() { :; }" "cat > x <<EOF" "STUB=1 $F --x" "EOF" "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:5:"
passes "echo \$((1 << 2))" "STUB=1 sh run.sh"
passes "cat <<< word" "STUB=1 sh run.sh"

name=a_script_without_the_name_sh_is_read_when_its_first_line_says_it_is_one
tree
put ci/hook '#!/bin/sh' "$F() { :; }" "STUB=1 $F"
judge 1 "FAIL ci/hook:3:"
tree
put ci/hook '#!/usr/bin/env bash' "$F() { :; }" "STUB=1 $F"
judge 1 "FAIL ci/hook:3:"
tree
put ci/notes.txt "$F() { :; }" "STUB=1 $F"
put ci/tool.py '#!/usr/bin/env python3' "$F() { :; }" "STUB=1 $F"
judge 0 green

name=a_tree_is_read_without_git_and_with_it
tree
put ci/a-test.sh "$F() { :; }" "STUB=1 $F"
put target/b-test.sh "$F() { :; }" "STUB=1 $F"
judge 1 "FAIL ci/a-test.sh:2:"
if grep -q 'target/b-test.sh' "$T/out"; then echo "FAIL $name: a directory named target is read"; failed=1; fi
tree
git -C "$T/tree" init -q 2> /dev/null
put ci/a-test.sh "$F() { :; }" "STUB=1 $F"
put ci/ignored/b-test.sh "$F() { :; }" "STUB=1 $F"
put .gitignore "ignored/"
judge 1 "FAIL ci/a-test.sh:2:"
if grep -q 'ignored/b-test.sh' "$T/out"; then echo "FAIL $name: a file git ignores is read"; failed=1; fi

name=wrong_arguments_are_refused
python3 "$CHECK" --nonsense > /dev/null 2>&1
[ "$?" = 2 ] || { echo "FAIL $name: exit $?, wanted 2"; failed=1; }

[ "$failed" = 0 ] && echo "shell-settings-test: all passed"
exit "$failed"
