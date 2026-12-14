#!/bin/sh
# The operator's hand test of preserve's snapshot helper on a Mac, as one run with one log: the checks H1 to H10 of
# ../../adr/mac-snapshots-through-a-root-helper.md, each as a line `ok` or `DIFFERS`, and the words the record needs where a
# check is "to see". Nothing of it has run on a Mac before; what each check shows is not known now.
#
# What it needs, once: the signed package of a release installed (`sudo installer -pkg PKG -target /`, as
# ../../../p-ledge/doc/package-on-a-mac.md has it), so that the helper and its launch daemon are the signed ones; the Developer ID
# Application identity of the same team in your keychain (it signs copies of the test's programs under other identifiers; if the
# keychain asks, answer Allow, never Always Allow; the script works the same if it does not ask); the Rust toolchain; and a
# Terminal in your own login session. It asks for sudo once (the checks that need another account or root) and twice for you
# to click in System Settings. The first run builds preserve and a drive tool (several minutes). H3 and H7 restart the installed
# helper (a kickstart, a kill): a hold of it that the run did not make (a backup of your own preserve serve) would lose its
# snapshot. The script looks for such a hold, a mount under $RUN_DIR that is not its own, before each, and stops with a line
# that names it; it finds no backup that has not begun to hold yet, so start none while it runs.
#
# On the Mac, in Terminal, from the root of a checkout of the commit under test. TEAM is your team identifier and IDENTITY the
# hash of the Developer ID Application identity (`security find-identity -v -p codesigning`):
#   sh crates/p-reserve/mac/hand-test/helper-run.sh --commit COMMIT --team TEAM --identity IDENTITY [--uninstall] [--work DIR] [--log FILE] [--target-dir DIR]
#   sh crates/p-reserve/mac/hand-test/helper-run.sh --undo [--work DIR]
# HELPER_TEST_ROOT is for its test (tests/helper-run-test.sh) alone.
# --uninstall  also runs H10: `sudo sh /usr/local/libexec/pledge/uninstall.sh`, which takes the WHOLE package away (pledge too);
#              install it again afterwards. Without it H10 is not run and the run says so.
# --work       default ${TMPDIR:-/tmp}/preserve-helper-hand-test (the name must end so): builds, copies, config.
# --log        default ${TMPDIR:-/tmp}/preserve-helper-hand-test.log; the record of the run, kept by --undo.
# --target-dir cargo's build directory; default WORK/target, so that --undo removes it too.
# --undo       ends what the run started, removes the snapshot, the file and the directory the run made, and WORK. A stopped
#              run (Ctrl-C, a failed step) leaves such things; run --undo before the next try.
#
# H8 also starts the daemon of the test's own copy, with no schedule and no job, and reads `file_access` from its status. A
# Unix socket's path is at most 103 bytes on a Mac and WORK is too long for it, so the socket is in a short directory
# /tmp/preserve-helper-sock-*, which the run removes after H8.
#
# The signed copies in $WORK/bin live only for the run: it removes them, and ends what runs from them, at every end, a
# failed step, Ctrl-C and a closed Terminal included
# (../../../../doc/adr/a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks.md). A power loss or kill -9
# leaves them; --undo removes them then.
# What a run leaves behind when it ends well: WORK without those copies (removed by --undo), and one entry in System
# Settings, Privacy and Security, Full Disk Access for $WORK/bin/preserve, which you remove by hand there (the script
# cannot). Everything it makes outside WORK is named in the log and removed again by the run or by --undo: a snapshot of
# its own, /private/var/tmp/preserve-helper-hand-test-* and the socket's directory. It removes no snapshot but the two it
# made, by exact name.
# Exit code: 0 every check as expected, or the undo is done; 1 a check differed or something is left; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

HELPER_ID=de.c-it-work.procession.preserve.helper
PRESERVE_ID=de.c-it-work.procession.preserve
OTHER_ID=de.c-it-work.procession.preserve.other
HELPER=/usr/local/libexec/preserve/preserve-helper
PLIST=/Library/LaunchDaemons/$HELPER_ID.plist
RUN_DIR=/private/var/run/$HELPER_ID
STATE_DIR=/private/var/db/$HELPER_ID
OTHER_DIR_PREFIX=/private/var/tmp/preserve-helper-hand-test-

COMMIT=
TEAM=
IDENTITY=
UNINSTALL=0
UNDO=0
WORK=${TMPDIR:-/tmp}
WORK=${WORK%/}/preserve-helper-hand-test
LOG=${TMPDIR:-/tmp}
LOG=${LOG%/}/preserve-helper-hand-test.log
TARGET=
while [ $# -gt 0 ]; do
  case $1 in
    --commit) [ $# -ge 2 ] || { echo "--commit needs a value" >&2; exit 2; }; COMMIT=$2; shift 2 ;;
    --team) [ $# -ge 2 ] || { echo "--team needs a value" >&2; exit 2; }; TEAM=$2; shift 2 ;;
    --identity) [ $# -ge 2 ] || { echo "--identity needs a value" >&2; exit 2; }; IDENTITY=$2; shift 2 ;;
    --work) [ $# -ge 2 ] || { echo "--work needs a value" >&2; exit 2; }; WORK=${2%/}; shift 2 ;;
    --log) [ $# -ge 2 ] || { echo "--log needs a value" >&2; exit 2; }; LOG=$2; shift 2 ;;
    --target-dir) [ $# -ge 2 ] || { echo "--target-dir needs a value" >&2; exit 2; }; TARGET=$2; shift 2 ;;
    --uninstall) UNINSTALL=1; shift ;;
    --undo) UNDO=1; shift ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case $WORK in
  /*preserve-helper-hand-test) ;;
  *) echo "--work must be an absolute path ending in preserve-helper-hand-test: $WORK" >&2; exit 2 ;;
esac

is_date() { # a local snapshot's date as tmutil names it, and nothing else
  case $1 in
    [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]-[0-9][0-9][0-9][0-9][0-9][0-9]) return 0 ;;
    *) return 1 ;;
  esac
}

# The programs of the run's copies, as a pattern for the start of a command line: WORK/bin/ with what a pattern reads as more
# than itself escaped (a Mac's $TMPDIR can hold a `+`). The run's processes start from there; a process that only names WORK
# in an argument is not the run's.
bin_pattern() { printf '^%s' "$(printf '%s' "$WORK/bin/" | sed 's/[][\\.*^$+?(){}|]/\\&/g')"; }

# Holds of the installed helper that this run did not make, one mount to a line: a mount under its run directory that is not
# one of the paths given. A kickstart or a kill of the helper ends them, and whoever holds one (the backup of the person's own
# preserve serve) loses its snapshot.
others_holds() {
  mount | sed -n "s| on \\($RUN_DIR/[^ ]*\\) (.*|\\1|p" | grep -vxF -e "${1:-/none}" -e "${2:-/none}"
}

# Removes the socket's directory that WORK records. Only a name this script makes, a directory of this user, counts.
remove_short_dir() {
  [ -f "$WORK/short.dir" ] || return 0
  d=$(cat "$WORK/short.dir")
  case $d in
    /tmp/preserve-helper-sock-??????) case ${d#/tmp/preserve-helper-sock-} in *[!A-Za-z0-9]*) return 0 ;; esac ;;
    *) return 0 ;;
  esac
  if [ -d "$d" ] && [ ! -h "$d" ] && [ -O "$d" ]; then rm -rf "$d"; fi
  [ ! -e "$d" ]
}

if [ "$UNDO" = 1 ]; then
  left=0
  # Before anything is ended: a WORK that this script did not make (--work is free) has nothing of the run in it.
  if [ -d "$WORK" ] && [ ! -f "$WORK/.made-by-helper-run" ]; then
    echo "$WORK exists and was not made by this script; left alone" >&2
    exit 1
  fi
  if [ -d "$WORK" ]; then
    # The run started its copies by the path pwd -P gives, which on a Mac is not the one of $TMPDIR (/var is a link).
    WORK=$(cd "$WORK" && pwd -P) || exit 2
    # What runs from the run's copies: the drive tool's holds and the daemon of H8.
    pkill -f "$(bin_pattern)" 2>/dev/null
    sleep 1
    pkill -9 -f "$(bin_pattern)" 2>/dev/null
    # A kill is not waited for by the system: what is still there at the end of this wait is told below.
    n=0
    while pgrep -f "$(bin_pattern)" >/dev/null 2>&1 && [ "$n" -lt 1200 ]; do sleep 0.1; n=$((n + 1)); done
  fi
  # The snapshot the run made for H7, by its exact name, and the directory of another user's file.
  if [ -f "$WORK/theirs.date" ]; then
    d=$(cat "$WORK/theirs.date")
    if is_date "$d"; then
      if tmutil listlocalsnapshots / 2>/dev/null | grep -q "^com.apple.TimeMachine.$d.local\$"; then
        tmutil deletelocalsnapshots "$d" >/dev/null 2>&1
        if tmutil listlocalsnapshots / 2>/dev/null | grep -q "^com.apple.TimeMachine.$d.local\$"; then
          echo "the snapshot $d is still there: tmutil deletelocalsnapshots $d" >&2
          left=1
        fi
      fi
    fi
  fi
  if [ -f "$WORK/other.dir" ]; then
    d=$(cat "$WORK/other.dir")
    case $d in
      "$OTHER_DIR_PREFIX"*[0-9]) [ -d "$d" ] && sudo rm -rf "$d" ;;
    esac
    if [ -e "$d" ]; then echo "$d is still there" >&2; left=1; fi
  fi
  if ! remove_short_dir; then echo "$(cat "$WORK/short.dir") is still there" >&2; left=1; fi
  rm -rf "$WORK"
  if [ -e "$WORK" ] || pgrep -f "$(bin_pattern)" >/dev/null 2>&1; then
    echo "something is left under $WORK" >&2
    left=1
  fi
  [ "$left" = 0 ] || exit 1
  echo "undone: $WORK is gone and nothing runs from it; the log $LOG is kept; remove the Full Disk Access entry for $WORK/bin/preserve in System Settings if you added one"
  exit 0
fi

[ -n "$COMMIT" ] || { echo "--commit COMMIT is required: the commit this run is for" >&2; exit 2; }
[ -n "$TEAM" ] || { echo "--team TEAM is required: your team identifier" >&2; exit 2; }
[ -n "$IDENTITY" ] || { echo "--identity IDENTITY is required: the hash of your Developer ID Application identity" >&2; exit 2; }
case $TEAM in
  [A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9]) ;;
  *) echo "--team is ten capital letters or digits: $TEAM" >&2; exit 2 ;;
esac
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd -P) || exit 2
[ -f "$ROOT/crates/p-reserve/examples/helper-drive.rs" ] || { echo "not in a checkout that has the drive tool: $ROOT" >&2; exit 2; }
if [ -e "$WORK" ]; then
  echo "$WORK exists: a run was stopped; run --undo first" >&2
  exit 2
fi
mkdir -p "$WORK/tmp" "$WORK/bin" || exit 2
WORK=$(cd "$WORK" && pwd -P) || exit 2
[ -n "$TARGET" ] || TARGET=$WORK/target
: >"$WORK/.made-by-helper-run"
# The run's copies as pkill reads them, an extended regular expression.
BIN_RE=$(bin_pattern)
# The end of every run: no signed copy outlives it. What runs from them ends first (a hold, the daemon of H8); a second
# signal does not break this off.
remove_copies() {
  trap '' HUP INT TERM
  pkill -9 -f "$BIN_RE" 2>/dev/null
  rm -rf "${WORK:?}/bin"
  [ ! -e "$WORK/bin" ] || echo "STILL THERE: $WORK/bin; then: sh $0 --undo" >&2
}
trap remove_copies EXIT
trap 'exit 1' HUP INT TERM
: >"$LOG" || exit 2

FAILED=0
say() { printf '%s\n' "$*" | tee -a "$LOG"; }
note() { printf '%s\n' "$*" >>"$LOG"; }
check() { # name, ok (0 or 1), what was seen
  if [ "$2" = 0 ]; then say "ok      $1"; else say "DIFFERS $1: $3"; FAILED=1; fi
}
see() { say "to see  $1: $2"; }
stop() { say "STOP: $1; the log is $LOG; then: sh $0 --undo"; exit 1; }
ret() { [ "$1" = 0 ] && echo 0 || echo 1; }
snapshots() { tmutil listlocalsnapshots / 2>&1 | grep '^com.apple.TimeMachine\.' | sort; }
# The snapshots now, without the one this run made for H7 (once there is one), against the set before the run.
same_as_before() { snapshots | grep -v "^com.apple.TimeMachine.${THEIRS:-none}.local\$" | diff - "$BEFORE" >/dev/null 2>&1; }
# A drive tool in the background: its output in $WORK/NAME.out, its pid in $WORK/NAME.pid. Waits for "hold ok".
hold_start() { # name, copy, seconds
  "$WORK/bin/$2" "$TEAM" hold "$3" >"$WORK/$1.out" 2>&1 &
  echo $! >"$WORK/$1.pid"
  n=0
  while [ "$n" -lt 180 ]; do
    if grep -q '^hold ok ' "$WORK/$1.out"; then return 0; fi
    if grep -q '^hold ' "$WORK/$1.out" && ! grep -q '^hold ok ' "$WORK/$1.out"; then return 1; fi
    sleep 1; n=$((n + 1))
  done
  return 1
}
hold_path() { sed -n 's/^hold ok hold=[0-9]* path=//p' "$WORK/$1.out" | head -n 1; }
gone_within() { # seconds, path: the path is gone and not mounted
  n=0
  while [ "$n" -lt "$1" ]; do
    if [ ! -e "$2" ] && ! mount | grep -q " on $2 "; then return 0; fi
    sleep 1; n=$((n + 1))
  done
  return 1
}

note "preserve snapshot helper, hand test of a Mac"
note "date:        $(date -u '+%Y-%m-%dT%H:%M:%SZ')"
note "work:        $WORK"
note "terminal:    ${TERM_PROGRAM:-unknown} (the grant of Full Disk Access of a program started from it may be the terminal's)"

# 0. The machine, the commit, the installed package.
OS=$(uname -s)
note "uname:       $(uname -a)"
[ "$OS" = Darwin ] && note "sw_vers:     $(sw_vers 2>&1 | tr '\n' ' ')"
check "this is a Mac" "$([ "$OS" = Darwin ] && echo 0 || echo 1)" "uname says $OS"
[ "$OS" = Darwin ] || stop "this test runs on a Mac only"
HEAD_COMMIT=$(git -C "$ROOT" rev-parse HEAD 2>&1)
note "HEAD:        $HEAD_COMMIT"
case $HEAD_COMMIT in "$COMMIT"*) r=0 ;; *) r=1 ;; esac
check "the checkout is commit $COMMIT" "$r" "HEAD is $HEAD_COMMIT"
DIRTY=$(git -C "$ROOT" status --porcelain -- crates Cargo.lock 2>&1)
check "no change to crates or Cargo.lock in the checkout" "$([ -z "$DIRTY" ] && echo 0 || echo 1)" "$(printf '%s' "$DIRTY" | head -n 3 | tr '\n' ' ')"
command -v cargo >/dev/null 2>&1 || stop "no cargo on the path; install the Rust toolchain of the workspace"
sudo -v || stop "sudo is needed"
for f in "$HELPER" "$PLIST" /usr/local/bin/preserve; do
  check "$f is installed" "$([ -f "${HELPER_TEST_ROOT:-}$f" ] && echo 0 || echo 1)" "not there: install the signed package first"
done
[ "$FAILED" = 0 ] || stop "the signed package of a release is not installed"
codesign --display --verbose=4 "$HELPER" >"$WORK/helper.sig" 2>&1
cat "$WORK/helper.sig" >>"$LOG"
check "the installed helper is signed under $HELPER_ID by team $TEAM" \
  "$(grep -q "^Identifier=$HELPER_ID\$" "$WORK/helper.sig" && grep -q "^TeamIdentifier=$TEAM\$" "$WORK/helper.sig" && echo 0 || echo 1)" "see helper.sig in the log"
note "launchd:     $(sudo launchctl print "system/$HELPER_ID" 2>&1 | head -n 12 | tr '\n' ' ')"
check "launchd knows the helper's service" "$(sudo launchctl print "system/$HELPER_ID" >/dev/null 2>&1 && echo 0 || echo 1)" "launchctl print system/$HELPER_ID fails; the package's postinstall did not load it"
[ "$FAILED" = 0 ] || stop "the helper is not as the package installs it"

# 1. The programs of the test: built here, signed as copies under identifiers of their own.
note "--- cargo build"
(
  cd "$ROOT" &&
    TMPDIR=$WORK/tmp CARGO_TARGET_DIR=$TARGET \
      cargo build -p p-reserve --features engine-rustic --bin preserve --example helper-drive
) >"$WORK/cargo.out" 2>&1
STATUS=$?
cat "$WORK/cargo.out" >>"$LOG"
check "cargo build exits 0" "$(ret "$STATUS")" "exit code $STATUS; the log has its output"
[ "$STATUS" = 0 ] || stop "the programs are not built"
for pair in "preserve:$TARGET/debug/preserve:$PRESERVE_ID" "drive-preserve:$TARGET/debug/examples/helper-drive:$PRESERVE_ID" \
  "drive-other:$TARGET/debug/examples/helper-drive:$OTHER_ID"; do
  name=${pair%%:*}; rest=${pair#*:}; from=${rest%%:*}; id=${rest#*:}
  cp "$from" "$WORK/bin/$name" || stop "cannot copy $from"
  # With the hardened runtime, as a release signs preserve: a copy under preserve's identifier without it takes in any
  # program's code (DYLD_INSERT_LIBRARIES), and with it what pledge and the helper give preserve alone. No --timestamp:
  # the requirement the helper holds does not ask for one, and the test needs no network. Whether the keychain asks is up
  # to it; this waits for the answer.
  codesign --force --options runtime --identifier "$id" --sign "$IDENTITY" "$WORK/bin/$name" </dev/null >"$WORK/sign-$name.out" 2>&1
  r=$?
  cat "$WORK/sign-$name.out" >>"$LOG"
  check "$name is signed under $id" "$(ret "$r")" "codesign exit code $r; the log has its words"
  codesign --display --verbose=4 "$WORK/bin/$name" </dev/null >"$WORK/flags-$name.out" 2>&1
  cat "$WORK/flags-$name.out" >>"$LOG"
  if ! grep -q '^CodeDirectory .* flags=0x10000(runtime) ' "$WORK/flags-$name.out"; then
    rm -f "$WORK/bin/$name"
    stop "$name is not signed with the hardened runtime and nothing else; the copy is removed"
  fi
done
# A copy signed by no team: the linker's ad-hoc signature is all it has.
cp "$TARGET/debug/examples/helper-drive" "$WORK/bin/drive-unsigned" || stop "cannot copy the drive tool"
codesign --force --sign - "$WORK/bin/drive-unsigned" </dev/null >>"$LOG" 2>&1
codesign --display --verbose=2 "$WORK/bin/drive-unsigned" 2>&1 | sed -n -E 's/^(Identifier|TeamIdentifier|Signature)=/drive-unsigned: \1=/p' >>"$LOG"
[ "$FAILED" = 0 ] || stop "the test's programs are not signed"
BEFORE=$WORK/snapshots.before
snapshots >"$BEFORE"
note "snapshots before (tmutil listlocalsnapshots /):"
cat "$BEFORE" >>"$LOG"

# H1 helper_serves_only_the_signed_preserve
for c in drive-other drive-unsigned; do
  out=$("$WORK/bin/$c" "$TEAM" status 2>&1); r=$?
  note "H1 $c: exit $r: $out"
  check "H1 helper_serves_only_the_signed_preserve: $c is not answered" "$([ "$r" = 3 ] && ! printf '%s' "$out" | grep -q answered && echo 0 || echo 1)" "exit $r, said: $out"
done
out=$("$WORK/bin/drive-preserve" "$TEAM" status 2>&1); r=$?
note "H1 drive-preserve: exit $r: $out"
check "H1 helper_serves_only_the_signed_preserve: a program signed as preserve is answered" "$([ "$r" = 0 ] && printf '%s' "$out" | grep -q '^status answered' && echo 0 || echo 1)" "exit $r, said: $out"

# H2 exec_after_connect_is_not_preserve: a program of another identifier runs the signed preserve to its end while its
# own connection stays open, and then asks. (The drive tool runs it as a child: libxpc does not carry a connection across an
# exec, so this is the nearest shape a program can make; what the record's finding means for the service is read from the
# answer.)
out=$("$WORK/bin/drive-other" "$TEAM" spawn-take /usr/local/bin/preserve 2>&1); r=$?
note "H2: exit $r: $out"
check "H2 exec_after_connect_is_not_preserve: nothing is taken" "$([ "$r" = 3 ] && ! printf '%s' "$out" | grep -q 'take ok' && echo 0 || echo 1)" "exit $r, said: $out"
if [ "$(snapshots | diff - "$BEFORE" >/dev/null 2>&1; echo $?)" != 0 ]; then say "DIFFERS H2: a snapshot appeared that was not there before"; FAILED=1; fi

# The file of another user, made before the snapshot of H3 to H6, in the Data volume's own /private/var/tmp.
OTHER=$OTHER_DIR_PREFIX$$
echo "$OTHER" >"$WORK/other.dir"
sudo -u nobody mkdir "$OTHER" && sudo -u nobody sh -c "umask 077; echo secret > $OTHER/file" >>"$LOG" 2>&1
sudo chmod 755 "$OTHER"
check "a file of the user nobody, mode 0600, is in $OTHER" "$([ -d "$OTHER" ] && echo 0 || echo 1)" "it was not made"

# H3 helper_mounts_with_or_without_full_disk_access
out=$("$WORK/bin/drive-preserve" "$TEAM" take 2>&1); r=$?
note "H3: exit $r: $out"
if printf '%s' "$out" | grep -q 'refused helper-needs-full-disk-access'; then
  see "H3 helper_mounts_with_or_without_full_disk_access" "the helper needs Full Disk Access for mount_apfs: take answered helper-needs-full-disk-access"
  say "Grant it: System Settings, Privacy and Security, Full Disk Access, + , add $HELPER (Cmd-Shift-G to type the path), switch it on."
  say "Then press Return here."
  read -r _ </dev/tty || stop "no terminal to wait on"
  [ -z "$(others_holds)" ] || stop "the installed helper holds a snapshot that this run did not make ($(others_holds | tr '\n' ' ')): a backup of your own preserve runs. A kickstart would end it; let it end, then sh $0 --undo and start again"
  sudo launchctl kickstart -k "system/$HELPER_ID" >>"$LOG" 2>&1
  out=$("$WORK/bin/drive-preserve" "$TEAM" take 2>&1); r=$?
  note "H3 after the grant: exit $r: $out"
  check "H3 after the grant the helper mounts" "$([ "$r" = 0 ] && printf '%s' "$out" | grep -q 'take ok' && echo 0 || echo 1)" "exit $r, said: $out"
elif [ "$r" = 0 ] && printf '%s' "$out" | grep -q 'take ok'; then
  see "H3 helper_mounts_with_or_without_full_disk_access" "the helper mounts without Full Disk Access of its own (unless the helper has the grant from an earlier try)"
else
  check "H3 helper_mounts_with_or_without_full_disk_access: take either mounts or says helper-needs-full-disk-access" 1 "exit $r, said: $out"
fi
sleep 2
check "H3 a take whose connection ended left no snapshot and no mount" "$(snapshots | diff - "$BEFORE" >/dev/null 2>&1 && echo 0 || echo 1)" "tmutil lists another set than before"

# H9, H4 and H5 on one hold, held by a program that stays.
hold_start hold1 drive-preserve 600 || stop "no hold: $(cat "$WORK/hold1.out")"
P=$(hold_path hold1)
note "hold path: $P"
case $P in "$RUN_DIR"/*) r=0 ;; *) r=1 ;; esac
check "the hold's path is under $RUN_DIR" "$r" "the path is $P"
snapshots >"$WORK/snapshots.during"
cat "$WORK/snapshots.during" >>"$LOG"
note "mount lines: $(mount | grep " on $P " | head -n 3)"
see "H9 tmutil_snapshot_holds_the_data_volume" "$(diff "$BEFORE" "$WORK/snapshots.during" | sed -n 's/^> //p' | tr '\n' ' ') mounted on $P; volumes: $(tmutil listlocalsnapshots /System/Volumes/Data 2>&1 | head -n 3 | tr '\n' ' ')"
check "H9 the mount shows the Data volume: $P/Users is there" "$([ -d "$P/Users" ] && echo 0 || echo 1)" "no Users directory under the mount"
check "H9 the mount is read-only and not browsable" "$(mount | grep " on $P " | grep -q 'read-only' && mount | grep " on $P " | grep -q 'nobrowse' && echo 0 || echo 1)" "mount says: $(mount | grep " on $P ")"
out=$(touch "$P/Users/preserve-helper-hand-test-write" 2>&1); r=$?
note "H4 write: exit $r: $out"
check "H4 mount_is_read_only_and_owners_hold: a write under the mount fails" "$([ "$r" != 0 ] && printf '%s' "$out" | grep -q 'Read-only file system' && echo 0 || echo 1)" "exit $r, said: $out"
out=$(cat "$P$OTHER/file" 2>&1); r=$?
note "H4 read: exit $r: $out"
check "H4 mount_is_read_only_and_owners_hold: a file of another user, mode 0600, cannot be read through the mount" "$([ "$r" != 0 ] && printf '%s' "$out" | grep -q 'Permission denied' && echo 0 || echo 1)" "exit $r, said: $out"
out=$(sudo -u nobody ls "$P" 2>&1); r=$?
note "H5 as nobody: exit $r: $out"
check "H5 other_user_cannot_enter_the_mount: another user cannot list the mount's directory" "$([ "$r" != 0 ] && printf '%s' "$out" | grep -q 'Permission denied' && echo 0 || echo 1)" "exit $r, said: $out"
out=$(ls -ld "$RUN_DIR" "$RUN_DIR/$(id -u)" 2>&1)
note "modes: $out"
check "H5 the user's directory is the user's and 0700" "$(ls -ld "$RUN_DIR/$(id -u)" 2>/dev/null | grep -q "^drwx------.* $(id -un) " && echo 0 || echo 1)" "$out"

# H6 end_of_connection_releases: the holder is killed, not asked.
kill -9 "$(cat "$WORK/hold1.pid")" 2>/dev/null
wait "$(cat "$WORK/hold1.pid")" 2>/dev/null
check "H6 end_of_connection_releases: the mount is gone within 30 s of the kill" "$(gone_within 30 "$P" && echo 0 || echo 1)" "$P is still there or mounted"
check "H6 end_of_connection_releases: the snapshot is gone" "$(snapshots | diff - "$BEFORE" >/dev/null 2>&1 && echo 0 || echo 1)" "tmutil lists: $(snapshots | tr '\n' ' ')"

# H7 helper_removes_only_its_own: a snapshot of Time Machine's kind that the helper did not make stays through a helper that
# dies holding its own and starts again.
out=$(tmutil localsnapshot 2>&1)
note "H7 theirs: $out"
THEIRS=$(printf '%s' "$out" | sed -n 's/.*date: //p' | head -n 1)
if is_date "$THEIRS"; then echo "$THEIRS" >"$WORK/theirs.date"; else stop "tmutil localsnapshot said: $out"; fi
hold_start hold2 drive-preserve 600 || stop "no hold: $(cat "$WORK/hold2.out")"
P2=$(hold_path hold2)
[ -z "$(others_holds "$P2")" ] || stop "the installed helper holds a snapshot that this run did not make ($(others_holds "$P2" | tr '\n' ' ')): a backup of your own preserve runs. Killing the helper would end it; let it end, then sh $0 --undo and start again"
sudo pkill -9 -f "$HELPER" >>"$LOG" 2>&1
wait "$(cat "$WORK/hold2.pid")" 2>/dev/null
note "after the kill: $(mount | grep " on $P2 " | head -n 1)"
see "H7 helper_removes_only_its_own" "after the helper was killed with a hold: mount present: $(mount | grep -q " on $P2 " && echo yes || echo no)"
out=$("$WORK/bin/drive-preserve" "$TEAM" status 2>&1); r=$?
note "H7 start: exit $r: $out"
check "H7 the helper starts again and answers" "$([ "$r" = 0 ] && echo 0 || echo 1)" "exit $r, said: $out"
check "H7 the killed helper's mount is gone after its start" "$(gone_within 30 "$P2" && echo 0 || echo 1)" "$P2 is still there or mounted"
now=$(snapshots)
check "H7 helper_removes_only_its_own: the snapshot it did not make is still there" "$(printf '%s\n' "$now" | grep -q "^com.apple.TimeMachine.$THEIRS.local\$" && echo 0 || echo 1)" "tmutil lists: $(printf '%s' "$now" | tr '\n' ' ')"
check "H7 the helper's own snapshot is gone" "$(same_as_before && echo 0 || echo 1)" "tmutil lists: $(printf '%s' "$now" | tr '\n' ' ')"

# The daemon of the test's copy: it keeps no schedule here and is asked nothing but its status.
daemon_start() {
  rm -f "$SHORT/s/p-reserve.sock"
  "$PRES" serve --config "$WORK/p-reserve.toml" --ledger "$WORK/state/ledger.prom" --socket-dir "$SHORT/s" >>"$WORK/serve.out" 2>&1 &
  DAEMON=$!
  n=0
  while [ ! -S "$SHORT/s/p-reserve.sock" ] && [ "$n" -lt 30 ]; do sleep 1; n=$((n + 1)); done
}
daemon_stop() { kill "$DAEMON" 2>/dev/null; wait "$DAEMON" 2>/dev/null; }
# `file_access` of the daemon's status: its value, `absent` for a status without it, `no-answer` where there is no status.
file_access() {
  # On a Mac a status asks pledge for the freshness limits first, which may take its time: a minute, then give up.
  if ! perl -MIO::Socket::UNIX -e '
    alarm 60;
    my $s = IO::Socket::UNIX->new(Peer => $ARGV[0]) or die "connect: $!\n";
    print $s qq({"schema_version":1,"type":"hello","client":"hand-test"}\n);
    defined(<$s>) or die "no hello\n";
    print $s qq({"schema_version":1,"type":"status","id":"1"}\n);
    my $line = <$s>;
    defined $line && $line =~ /"can":/ or die "no status\n";
    print $line;
  ' "$SHORT/s/p-reserve.sock" >"$WORK/status.json" 2>>"$LOG"; then
    echo no-answer
    return
  fi
  cat "$WORK/status.json" >>"$LOG"
  v=$(sed -n 's/.*"file_access":"\([a-z]*\)".*/\1/p' "$WORK/status.json")
  echo "${v:-absent}"
}

# H8 preflight_names_missing_full_disk_access. A Mac's preserve has one target, the site's, which comes from pledge: this
# run has none of its own to store into. What it shows is the preflight: without the grant the run ends at it, with the grant
# it goes past it and ends at the site's target. A run that stores a tree read from a snapshot is the first backup's script.
# The daemon's status says the same of the grant as `file_access`.
SRC=$WORK/data
mkdir -p "$SRC" "$WORK/state" || stop "cannot make the source"
printf 'hand test %s\n' "$$" >"$SRC/file.txt"
cat >"$WORK/p-reserve.toml" <<CONF
ledger = "$WORK/state/ledger.prom"

[[source]]
name = "hand"
path = "$SRC"
snapshot = "required"

[[pair]]
source = "hand"
target = "site"
CONF
PRES="$WORK/bin/preserve"
# With a repository password of your own the second run could store the test's file into your real backup: it is not made.
OWN_PASSWORD="$HOME/Library/Application Support/p-reserve/repository-password"
out=$("$PRES" run --format json --config "$WORK/p-reserve.toml" 2>"$WORK/run1.err"); r=$?
note "H8 run 1: exit $r: $out"; cat "$WORK/run1.err" >>"$LOG"
SHORT=$(mktemp -d /tmp/preserve-helper-sock-XXXXXX) || stop "cannot make the socket's directory"
printf '%s\n' "$SHORT" >"$WORK/short.dir" || stop "cannot record $SHORT"
daemon_start
a=$(file_access)
note "H8 status of the daemon: file_access $a"
if printf '%s' "$out" | grep -q 'no-file-access'; then
  check "H8 preflight_names_missing_full_disk_access: without the grant the run is failed with no-file-access, exit 3" "$([ "$r" = 3 ] && echo 0 || echo 1)" "exit $r"
  check "H8 the words on standard error say how to grant it" "$(grep -q 'Full Disk Access' "$WORK/run1.err" && echo 0 || echo 1)" "$(head -n 2 "$WORK/run1.err" | tr '\n' ' ')"
  check "H8 no snapshot was taken by the refused run" "$(same_as_before && echo 0 || echo 1)" "tmutil lists: $(snapshots | tr '\n' ' ')"
  check "H8 without the grant the daemon's status says file_access missing" "$([ "$a" = missing ] && echo 0 || echo 1)" "it says $a; the log has the daemon's answer, $WORK/serve.out its words"
  say "Grant it: System Settings, Privacy and Security, Full Disk Access, + , add $PRES (Cmd-Shift-G to type the path), switch it on."
  say "Then press Return here."
  read -r _ </dev/tty || stop "no terminal to wait on"
  see "H8 a daemon that was running when the grant was given" "its status now says file_access $(file_access)"
  daemon_stop
  daemon_start
  a=$(file_access)
  check "H8 a daemon started after the grant says file_access granted" "$([ "$a" = granted ] && echo 0 || echo 1)" "it says $a; the log has the daemon's answer, $WORK/serve.out its words"
  if [ -e "$OWN_PASSWORD" ]; then
    say "H8 the run after the grant: not made, $OWN_PASSWORD exists and the run could reach your own backup"
  else
    out=$("$PRES" run --format json --config "$WORK/p-reserve.toml" 2>"$WORK/run2.err"); r=$?
    note "H8 run 2: exit $r: $out"; cat "$WORK/run2.err" >>"$LOG"
    past=1
    if [ "$r" = 3 ] && ! printf '%s' "$out" | grep -q 'file-access'; then
      if printf '%s' "$out" | grep -Eq '"cause":"(no-backup|unavailable|refused|pledge-unreachable)"|"outcome":"not-run"'; then past=0; fi
    fi
    check "H8 after the grant the run goes past the preflight and ends at the site's target, exit 3" "$past" "exit $r, said: $out; standard error: $(head -n 3 "$WORK/run2.err" 2>/dev/null | tr '\n' ' ')"
  fi
else
  check "H8 preflight_names_missing_full_disk_access: the run was refused without the grant" 1 "exit $r, said: $out; $PRES has the grant already (or the terminal does: ${TERM_PROGRAM:-unknown}); remove it in System Settings and run again"
fi
daemon_stop
cat "$WORK/serve.out" >>"$LOG"
check "the socket's directory of H8 is removed" "$(remove_short_dir && echo 0 || echo 1)" "$SHORT is there"
check "no snapshot of a run is left: only the snapshot of H7 is there, and nothing is mounted under the user's directory" \
  "$(same_as_before && [ -z "$(ls -A "$RUN_DIR/$(id -u)" 2>/dev/null)" ] && echo 0 || echo 1)" \
  "tmutil lists: $(snapshots | tr '\n' ' '); mounts: $(ls -A "$RUN_DIR/$(id -u)" 2>&1 | tr '\n' ' ')"

# H10 uninstall_leaves_no_helper
if [ "$UNINSTALL" = 1 ]; then
  sudo sh /usr/local/libexec/pledge/uninstall.sh >"$WORK/uninstall.out" 2>&1
  r=$?
  cat "$WORK/uninstall.out" >>"$LOG"
  check "H10 uninstall.sh exits 0" "$(ret "$r")" "exit code $r; the log has its words"
  for f in "$PLIST" "$HELPER" "$STATE_DIR" "$RUN_DIR"; do
    check "H10 uninstall_leaves_no_helper: $f is gone" "$([ ! -e "$f" ] && echo 0 || echo 1)" "it is there"
  done
  check "H10 launchd does not know the helper" "$(sudo launchctl print "system/$HELPER_ID" >/dev/null 2>&1 && echo 1 || echo 0)" "launchctl print system/$HELPER_ID succeeds"
  check "H10 the snapshot the helper did not make is still there" "$(snapshots | grep -q "^com.apple.TimeMachine.$THEIRS.local\$" && echo 0 || echo 1)" "tmutil lists: $(snapshots | tr '\n' ' ')"
  see "H10 no Full Disk Access entry for the two identifiers" "open System Settings, Privacy and Security, Full Disk Access: there is no entry for /usr/local/bin/preserve and none for the helper (the script cannot read the grants)"
else
  say "H10 uninstall_leaves_no_helper: not run (it takes the whole package away); run again with --uninstall when the rest is as expected"
fi

# The run's own leavings: the snapshot of H7 by its exact name, and the other user's file.
tmutil deletelocalsnapshots "$THEIRS" >>"$LOG" 2>&1
sudo rm -rf "$OTHER" >>"$LOG" 2>&1
check "the snapshot of this run is removed" "$(snapshots | grep -q "^com.apple.TimeMachine.$THEIRS.local\$" && echo 1 || echo 0)" "tmutil deletelocalsnapshots $THEIRS failed"
check "$OTHER is removed" "$([ -e "$OTHER" ] && echo 1 || echo 0)" "it is there"
if pgrep -f "$WORK/bin/" >/dev/null 2>&1; then r=1; else r=0; fi
check "no drive tool and no daemon of the run is still running" "$r" "run --undo"

if [ "$FAILED" = 0 ]; then
  say "all checks as expected, for commit $HEAD_COMMIT on macOS $(sw_vers -productVersion); the lines 'to see' are what the record needs; the log is $LOG; now: sh $0 --undo, and remove $PRES from Full Disk Access in System Settings"
  exit 0
fi
say "a check differed; the log is $LOG; then: sh $0 --undo"
exit 1
