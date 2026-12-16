#!/bin/sh
# The sweep's first look, before any step: the directory the tests will work under (TMPDIR, else /tmp) and every directory
# above it must not be writable by group or others unless it is sticky. Two tests of p-act (crates/p-act/src/keygen.rs) refuse
# an ssh-keygen below a directory that is, and a TMPDIR made under umask 002 is: the sweep was red in step test, far from
# the cause. Here it stops at once and names the directory.
#
#   sh ci/sweep/tmpdir-check.sh DIR     exit 0 and no output where DIR passes; else one line STOP: ... and exit 2
#
# The rule is the product's, Keygen::at and problem() in crates/p-act/src/keygen.rs (every directory above the program,
# `mode & 0o022 != 0 && !sticky`). A shell cannot call it without a build, so it is written again here, for the modes alone: the
# owner part of that rule is not here (a test's own directory is its own). A change of the rule there is a change here.
dir=${1:?usage: sh ci/sweep/tmpdir-check.sh DIR}
asked=$dir
# A directory the sweep will make itself is judged by the nearest one that exists.
while [ ! -d "$dir" ]; do
  case $dir in
    */*) dir=${dir%/*}; [ -n "$dir" ] || dir=/ ;;
    *) dir=. ;;
  esac
done
dir=$(cd -P "$dir" && pwd -P) || { echo "STOP: cannot look at the temporary directory $asked"; exit 2; }
while :; do
  # `drwxrwxr-x`: the sixth character is the group's write bit, the ninth the others', the tenth is t or T where sticky.
  perms=$(ls -ld "$dir" | awk '{ print substr($1, 1, 10) }')
  case $perms in
    d????w*|d???????w?)
      case $perms in
        ?????????[tT]) ;;
        *)
          mode=$(stat -c %a "$dir" 2> /dev/null || stat -f %Lp "$dir" 2> /dev/null) && mode=$(printf '%04d' "$mode") || mode=$perms
          echo "STOP: $dir (the temporary directory is $asked) can be written by its group or by others (mode $mode) and is not sticky, so the keygen tests of p-act refuse a program below it: use a temporary directory of mode 0755 or 0700 below directories that are not writable by others, or make this one so"
          exit 2
          ;;
      esac
      ;;
  esac
  [ "$dir" != / ] || break
  dir=${dir%/*}
  [ -n "$dir" ] || dir=/
done
exit 0
