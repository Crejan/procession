#!/bin/sh
# dialog-separate.sh PROGRAM SCRIPTED: the dialog program holds nothing of the script, and the build without a window
# nothing of a window. Reads both files, starts neither.
program=$1 scripted=$2
failed=0

ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; failed=1; }

# has FILE WORD
has() { LC_ALL=C grep -qa -- "$2" "$1"; }

for word in ScriptStep "SCRIPTED: no window"; do
  if ! has "$scripted" "$word"; then fail "the build without a window has no $word: this check looks for the wrong word"
  elif has "$program" "$word"; then fail "the_dialog_program_holds_nothing_of_the_script: $word"
  else ok "the_dialog_program_holds_nothing_of_the_script: $word"; fi
done
for word in AppKit NSWindow NSButton; do
  if ! has "$program" "$word"; then fail "the dialog program has no $word: this check looks for the wrong word"
  elif has "$scripted" "$word"; then fail "the_build_without_a_window_has_no_window: $word"
  else ok "the_build_without_a_window_has_no_window: $word"; fi
done
exit $failed
