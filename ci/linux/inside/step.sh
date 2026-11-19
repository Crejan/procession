#!/bin/sh
# Runs one step inside the container and ends its output with the result line the driver reads:
#   sh /ci/inside/step.sh NAME COMMAND [ARGUMENT...]
# Standard error is joined to standard output here, inside, so that the lines are in the order they were written and the result
# line is the last one. The driver (run.sh, through result_rc in lib.sh) takes the step's exit code from that line and treats a
# log that does not end with it as a step that did not finish. The name must be the one the driver expects.
name=${1:?usage: sh step.sh NAME COMMAND [ARGUMENT...]}
shift
[ "$#" -ge 1 ] || { echo "usage: sh step.sh NAME COMMAND [ARGUMENT...]"; exit 2; }
"$@" 2>&1
rc=$?
# An empty line first: the command's last line may have no newline, and the result line must stand alone.
echo
echo "CI-LINUX-RESULT step=$name rc=$rc"
exit "$rc"
