#!/bin/sh
# The flow of session.sh, against stand-ins for the hand scripts it calls and for the tools of macOS. It runs on Linux. It
# shows nothing of a Mac and nothing of the parts themselves. It shows what the driver does with them: what it owes and
# what it skips, the order of the parts, that it never removes the package while a part's keys are left, what it writes
# down and leaves; and, against the real scripts, that each option it passes is one they have and each line it reads is
# one they write. And session_names_a_work_directory_left: where a work directory of a hand script is there, the session's
# last lines name it with the command that removes it. The full sweep is a stand-in that prints as sweep.sh does:
# session_runs_the_full_sweep_last_and_never_counts_a_red_or_skipped_step_as_shown.
#   sh ci/hand-test/tests/session-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../.." && pwd -P) || exit 2
. "$HERE/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/session-test.XXXXXX") || exit 2
# T is the directory as the system names it (a Mac names /tmp as /private/tmp; the session names its checkout by what
# pwd -P says). TL reaches it through a link, as /tmp does on a Mac: the session's TMPDIR is given that way, so its work
# directories are named as TMPDIR gives them and its checkout as the system does.
T=$(cd "$T" && pwd -P) || exit 2
TL=$T.lnk
ln -s "$T" "$TL" || exit 2
trap 'rm -f "${TL:?}"; rm -rf "${T:?}"' EXIT

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

REPO=$T/repo STUBS=$T/stubs CALLS=$T/calls
export CALLS
mkdir -p "$REPO/ci/hand-test" "$STUBS" "$T/tmp" || exit 2

# -- a checkout with the driver, stand-ins for the parts and a file of each property's code ---------------------------------------
cp "$ROOT/ci/hand-test/session.sh" "$REPO/ci/hand-test/"
PH=$REPO/crates/p-ledge/mac/hand-test RH=$REPO/crates/p-reserve/mac/hand-test
mkdir -p "$PH" "$RH" "$REPO/crates/p-ledge/mac/dialog/window" "$REPO/crates/p-ledge/mac/src" "$REPO/crates/p-ledge/src" \
  "$REPO/crates/p-ledge/doc" "$REPO/crates/p-reserve-core/src" "$REPO/ci/package" "$REPO/ci/sweep" "$REPO/mac/apps/Sources/AppFrame" || exit 2
echo one > "$REPO/mac/apps/Sources/AppFrame/Frame.swift"
cp "$ROOT/crates/p-ledge/mac/hand-test/found.sh" "$ROOT/crates/p-ledge/mac/hand-test/bundle-facts.pl" "$PH/"
echo one > "$REPO/crates/p-ledge/mac/dialog/window/Window.swift"
echo one > "$REPO/crates/p-ledge/mac/src/Holder.swift"
for name in Call Desk Words; do echo one > "$REPO/crates/p-ledge/mac/src/$name.swift"; done
mkdir -p "$REPO/crates/p-ledge/mac/src/fake" && echo one > "$REPO/crates/p-ledge/mac/src/fake/Server.swift"
cp "$ROOT/crates/p-ledge/mac/hand-test/holder-steps.table" "$PH/"
echo one > "$REPO/crates/p-ledge/mac/Makefile"
echo one > "$REPO/crates/p-ledge/src/backup.rs"
echo one > "$REPO/crates/p-ledge/src/agents.rs"
echo one > "$REPO/crates/p-ledge/src/control_rules.rs"
echo one > "$REPO/crates/p-reserve-core/src/sftp.rs"
echo one > "$REPO/ci/package/package.sh"
printf '/target\n' > "$REPO/.gitignore"

# What every stand-in for a part does: it writes down its call, and a record as the part does.
cat > "$STUBS/part.sh" <<'STUB'
me=$1
shift
echo "$me $*" >> "$CALLS"
R=$HOME/procession-archives/hand-checks
head=$(git -C "$(dirname "$0")" rev-parse HEAD)
phase=all steps='' log='' undo=0 only=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --phase) phase=$2; shift 2 ;;
    --steps) steps=$2; shift 2 ;;
    --log) log=$2; shift 2 ;;
    --only) only=$2; shift 2 ;;
    --undo) undo=1; shift ;;
    *) shift ;;
  esac
done
stamp=$(date -u +%Y%m%dT%H%M%SZ)
good='every step as expected, or to see'
work=${TMPDIR:-/tmp}/preserve-$me-hand-test
case $me in
  package)
    if [ "$undo" = 1 ] || [ "$phase" = remove ]; then rm -f "$R/package.state"; else echo "INSTALLED='1'" > "$R/package.state"; fi
    admitted=''
    [ "$phase" != app ] || admitted='  | 41: as expected
  | 42: as expected
  | 43: as expected'
    [ "$phase" != preserve-app ] || admitted='  | 46: as expected
  | 47: as expected
  | 48: as expected'
    # Two parts of one second keep their records apart.
    [ "$undo" = 1 ] || printf 'part: %s\ncommit of this checkout: %s\n== result\nteam ABCDE12345\n%s\n%s\n' "$phase" "$head" "$admitted" "$good" > "$R/package-$stamp-$phase.log" ;;
  setup)
    if [ "$undo" = 1 ]; then [ -e "$HOME/keys-stay" ] || rm -f "$R/setup.state"; exit 0; fi
    if [ -e "$HOME/keys-stay" ]; then echo "R=x" > "$R/setup.state"; exit 1; fi
    printf 'commit of this checkout: %s\nbundle: b; person noa, site lab, broker x, vpn 0, backup 1\nmac_backup_key_is_the_enrolled_bound_key: so\nbound_key_not_on_agent_sock: so\n== result\n%s\n' "$head" "$good" > "$R/setup-$stamp.log" ;;
  run)
    [ "$undo" = 0 ] || exit 0
    { printf 'commit of the run (HEAD): %s\n== result\n' "$head"
      for n in $(echo "$steps" | tr ',' ' '); do echo "  | P$n: as expected"; done
      echo "differences: 0"; } > "$R/installed-approval-$stamp.log" ;;
  window)
    { printf '+ git -C x rev-parse HEAD\n%s\n== summary, step by step\n1: as expected\n' "$head"
      for n in $(echo "$steps" | tr ',' ' '); do echo "$n: as expected"; done; } > "$R/window-$stamp.log" ;;
  identity|control)
    if [ "$undo" = 1 ] || [ "$phase" = check ]; then rm -f "$R/$me.state"; else echo "R=x" > "$R/$me.state"; fi
    four=''
    [ "$phase" != check ] || four='== step 4: x'
    printf '+ git -C x rev-parse HEAD\n%s\n%s\n== summary, step by step\n%s\n' "$head" "$four" 'every step as expected or to see' > "$R/$me-$stamp-$phase.log" ;;
  app)
    if [ "$undo" = 1 ]; then rm -f "$R/pledge-app.state"; exit 0; fi
    printf 'part: %s\nthis record is for the commit %s\n== summary, step by step\nevery step as expected or to see\n' "$phase" "$head" > "$R/pledge-app-$stamp-$phase.log" ;;
  vpn)
    if [ "$undo" = 1 ]; then rm -f "$R/vpn.state"; exit 0; fi
    printf 'commit of this checkout: %s\npart: app\n== result\n%s\n' "$head" "$good" > "$R/vpn-$stamp.log" ;;
  pty) printf 'HEAD: %s\n== summary\n%s\n' "$head" "$good" > "$R/pty-$stamp.log" ;;
  bound)
    if [ "$undo" = 1 ]; then [ -e "$HOME/dirs-stay" ] || rm -rf "${TMPDIR:?}/pledge-bound-hand-test"; exit 0; fi
    [ "$undo" = 1 ] || printf 'HEAD:        %s\nok      one\nall checks as expected, for commit %s\n' "$head" "$head" > "$log" ;;
  helper|sftp)
    if [ "$undo" = 1 ]; then [ -e "$HOME/dirs-stay" ] || rm -rf "${work:?}"; exit 0; fi
    mkdir -p "$work"
    printf 'HEAD:        %s\nok      one\nall checks as expected, for commit %s\n' "$head" "$head" > "$log" ;;
  first-backup)
    if [ "$undo" = 1 ]; then rm -rf "${R:?}/first-backup.state"; [ -e "$HOME/dirs-stay" ] || rm -rf "${work:?}"; exit 0; fi
    { printf 'HEAD: %s\ncommit: %s\n' "$head" "$head"
      [ ! -e "$HOME/site-wrong-password" ] || echo "the site's path, read only with your own target: wrong-password"
      printf '== result\n'
      for p in $(echo "$only" | tr ',' ' '); do
        if [ "$p" = pruned ] && [ -e "$HOME/pruned-waits" ]; then echo "$p: not shown"; else echo "$p: as expected"; fi
      done
      printf 'the record, to send back:\nx\n'; } > "$R/first-backup-$stamp.log" ;;
esac
exit 0
STUB
# part FILE NAME: FILE is the stand-in for the part NAME. The stand-ins' common body lies in the checkout, whose commit it
# asks git for.
cp "$STUBS/part.sh" "$REPO/ci/stand-in.sh"
part() { printf '#!/bin/sh\nexec sh "%s" %s "$@"\n' "$REPO/ci/stand-in.sh" "$2" > "$1"; }
for name in package setup window identity control app vpn; do part "$PH/$name-run.sh" "$name"; done
part "$PH/run.sh" run
part "$REPO/ci/hand-test/pty-check.sh" pty
part "$RH/helper-run.sh" helper
part "$RH/sftp-run.sh" sftp
part "$PH/bound-run.sh" bound
part "$RH/first-backup-run.sh" first-backup

# The stand-in for the sweep: the lines sweep.sh prints, and a log a step under TMPDIR/sweep. Files in HOME choose a red step,
# skipped steps, or a Ctrl-C while it runs (INT to its process group, which is the session's).
cat > "$REPO/ci/sweep/sweep.sh" <<'STUB'
#!/bin/sh
echo "sweep args=$# TMPDIR=$TMPDIR LC_ALL=${LC_ALL-unset} stdin=$(wc -c | tr -d ' ')" >> "$CALLS"
out=$TMPDIR/sweep
mkdir -p "$out" || exit 2
echo "1234567 exit 9 is the commit's subject, no step"
date
failed=0
step() { echo "log of $1" > "$out/$1.log"; echo "$1 exit $2"; [ "$2" = 0 ] || failed=1; }
step fmt 0
if [ -e "$HOME/sweep-int" ]; then
  trap 'exit 130' INT
  echo "half a log" > "$out/build.log"
  kill -INT 0
  exit 130
fi
if [ -e "$HOME/sweep-red" ]; then step test 101; echo "      1 test x ... FAILED"; else step test 0; fi
echo "SKIPPED the checks of a stand-in" >> "$out/test.log"
if [ -e "$HOME/sweep-no-restic" ]; then echo "reserve-engine SKIPPED: restic is not on the PATH"; else step reserve-engine 0; fi
[ ! -e "$HOME/sweep-no-target" ] || echo "linux-check SKIPPED: the target is not installed"
step flow-ci-session 0
exit $failed
STUB

g() { git -C "$REPO" -c user.email=t@example.org -c user.name=t "$@"; }
commit() { g add -A && g commit -q -m "$1" && g tag -f release-test > /dev/null; }
g init -q . && commit one || exit 2

# -- the stand-ins for the tools -------------------------------------------------------------------------------------------------
mkdir "$STUBS/bin" || exit 2
tool() { printf '#!/bin/sh\n%s\n' "$2" > "$STUBS/bin/$1"; chmod 755 "$STUBS/bin/$1"; }
# cargo is also asked for the versions of rustfmt and clippy, before anything runs: no call to write down.
for name in cargo make; do tool "$name" "[ \"\${2:-}\" = --version ] || echo \"$name \$*\" >> \"\$CALLS\""; done
tool caffeinate 'echo "caffeinate $1" >> "$CALLS"; shift; exec "$@"'
for name in swiftc codesign swift pbcopy pbpaste open; do tool "$name" 'exit 0'; done
tool sudo 'echo "sudo $*" >> "$CALLS"'
tool pgrep 'exit 1'
# The scripts name a record by the second and wait a second so that two have two names. Here each stamp they ask for is
# the next one, and no second is waited for.
echo 0 > "$T/stamps"
tool date "[ \"\$*\" = '-u +%Y%m%dT%H%M%SZ' ] || exec /bin/date \"\$@\"
n=\$((\$(cat '$T/stamps') + 1))
echo \$n > '$T/stamps'
printf '20260101T%06dZ\\n' \$n"
tool sleep 'exit 0'
tool security 'if [ "$1" = cms ]; then
  echo "<key>com.apple.application-identifier</key><string>ABCDE12345.de.c-it-work.procession.pledge.holder</string>"
else
  echo "  1) 0123456789012345678901234567890123456789 \"Developer ID Application: A Person (ABCDE12345)\""
fi'
PATH=$STUBS/bin:$PATH
export PATH

HOME_DIR=$T/home
RECORDS=$HOME_DIR/procession-archives/hand-checks
# fresh: a person's home with the package of the release, the holder's profile and a bundle with a backup.
fresh() {
  rm -rf "${HOME_DIR:?}"
  mkdir -p "$HOME_DIR/Downloads" "$HOME_DIR/procession-archives/release-test/mac/release" "$RECORDS"
  echo pkg > "$HOME_DIR/procession-archives/release-test/mac/release/procession-release-test-arm64.pkg"
  echo profile > "$HOME_DIR/Downloads/holder.provisionprofile"
  cp "$ROOT/crates/p-ledge/contrib/noa-lab.pledge" "$HOME_DIR/Downloads/"
}
# The first answer is the question whether the administrator can enrol the person, the second the Go on?.
printf 'y\ny\n\n\n\n\n' > "$T/yes"
printf 'n\ny\n\n\n\n\n' > "$T/novpn"
printf 'n\n' > "$T/no"

# session ANSWERS ARGUMENTS...: one run of the driver, under limits of the kernel; RC, its output in $T/out.
session() {
  answers=$1
  shift
  : > "$CALLS"
  (ulimit -t 60; ulimit -f 20000
   HOME=$HOME_DIR TMPDIR=$TL/tmp SESSION_TTY=$answers SESSION_ROOT=$T/mac SSH_CONNECTION='' SSH_TTY='' \
     sh "$REPO/ci/hand-test/session.sh" --any-os "$@") < /dev/null > "$T/out" 2>&1
  RC=$?
}
called() { grep -qF -- "$1" "$CALLS"; }
# ran PART...: one of those parts or tools was called at all.
ran() { for name in "$@"; do ! grep -q "^$name " "$CALLS" || return 0; done; return 1; }
# order WORDS...: each is called, in that order.
order() {
  last=0
  for words in "$@"; do
    at=$(grep -nF -- "$words" "$CALLS" | head -n 1 | cut -d : -f 1)
    { [ -n "$at" ] && [ "$at" -gt "$last" ]; } || { echo "not in order: $words"; cat "$CALLS"; return 1; }
    last=$at
  done
}
record() { tail -n 1 "$T/out"; }

# -- a part that needs the administrator can be left owed -------------------------------------------------------------------------------
fresh
session "$T/novpn"
NAME=a_part_that_needs_the_administrator_can_be_left_owed
check "$NAME: no at the question leaves the part not run, with the rest run as before and the session ending as for any not-run part" \
  '[ "$RC" = 1 ] && ! ran vpn && ran setup window && order "setup --tag release-test --bundle" "window --steps" "package --phase remove" \
    && grep -q "^NOT run by this session: pledge.s app and the VPN" "$T/out" && ! grep -q "the VPN, with the administrator" "$T/out" \
    && grep -q "NOT RUN: pledge.s app and the VPN: the site.s administrator cannot enrol" "$(record)" || { cat "$T/out" "$CALLS"; false; }'
session "$T/yes" --list
check "$NAME: the property stays owed" 'grep -q "owed  *pledge.s app shows the VPN" "$T/out" || { cat "$T/out"; false; }'

# -- a first session: everything is owed --------------------------------------------------------------------------------------------
fresh
LC_ALL=POSIX
session "$T/yes"
LC_ALL=C
check "a first session goes through" '[ "$RC" = 0 ] || { cat "$T/out"; false; }'
check "what needs nobody, then the person's block in the designer's order, then the checks" \
  'order "cargo build -p p-ledge --example dialog-ask" "make -C" "pty " "identity --phase build" "control --phase build" \
    "sudo -v" "identity --phase sign" "control --phase sign" "package --phase install" "package --phase checks" "package --phase app" \
    "setup --tag release-test --bundle" \
    "run --installed --steps 24,28,29,30a" "window --steps 3,6,4,5,7,8,9,10,11,12" "vpn --app --tag release-test" "package --phase remove" "app --phase look" "identity --phase check" "control --phase check" \
    "sweep args=0"'
check "pledge's app is built and checked while nobody is needed" 'order "app --phase build" "sudo -v" "app --phase look"'
check "no part is given a commit it would find itself" '! grep -E "^(setup|window|run|package) .*--commit" "$CALLS"'
check "the second candidate's parts are not run" '! ran helper sftp bound'
check "the record is the last line, and has the parts' results" \
  '[ -f "$(record)" ] && grep -q "the setup: as expected" "$(record)" && grep -q "nothing of a part is left" "$(record)" && grep -q "the VPN profiles" "$(record)"'
check "the record names neither the team nor the identity" '! grep -qE "ABCDE12345|0123456789012345678901234567890123456789" "$(record)"'
check "nothing is left in the temporary directory" '[ -z "$(ls "$T/tmp")" ]'
check "with no value of the build scripts and no kept file, the profile is the one in Downloads" \
  'called "--holder-profile $HOME_DIR/Downloads/holder.provisionprofile"'

# -- the full sweep ----------------------------------------------------------------------------------------------------------------
# The first session has covered everything, so from here a change that is no person's property owes the sweep alone.
NAME=session_runs_the_full_sweep_last_and_never_counts_a_red_or_skipped_step_as_shown
# its_tmp: the temporary directory the stand-in sweep was given. its_record: the newest record of the sweep itself.
its_tmp() { sed -n 's/^sweep .* TMPDIR=\([^ ]*\) .*/\1/p' "$CALLS"; }
its_record() { ls "$RECORDS"/sweep-*.log | tail -n 1; }
listed() { session "$T/yes" --list; grep -q "$1 *the full sweep on this Mac" "$T/out"; }
change() { echo more >> "$REPO/ci/neutral" && commit neutral; }
# chosen FILE: the next sessions' stand-in sweep goes that way, and no other.
chosen() { rm -f "${HOME_DIR:?}"/sweep-*; : > "$HOME_DIR/$1"; }

check "$NAME: with nothing on its input, the starting locale, awake, and a short temporary directory that is then gone" \
  'grep -q "^sweep args=0 TMPDIR=/tmp/hs\.[^ ]* LC_ALL=POSIX stdin=0$" "$CALLS" && called "caffeinate -i" \
    && [ -n "$(its_tmp)" ] && [ ! -e "$(its_tmp)" ] || { cat "$T/out" "$CALLS"; false; }'
check "$NAME: each step is in the records, a test that skipped itself is named, and the logs are kept" \
  'grep -q "| flow-ci-session: as expected" "$(record)" && grep -qx "inside test, not shown: SKIPPED the checks of a stand-in" "$(its_record)" \
    && ls "$RECORDS"/steps-of-sweep-*/test.log > /dev/null && ! grep -q "^1234567: " "$(its_record)" || { cat "$T/out"; false; }'
check "$NAME: a clean run covers it" 'listed covered || { cat "$T/out"; false; }'
echo words > "$REPO/crates/p-ledge/doc/page.md" && commit page
check "$NAME: a changed .md asks for nothing" 'listed covered || { cat "$T/out"; false; }'
change
check "$NAME: any other change owes it, with no minute of a person and the time of the record" \
  'listed owed && grep -q "A person is needed for nothing" "$T/out" \
    && grep -q "needs 0 minutes of a person.*unattended time is about [0-9]* minutes, as in sweep-" "$T/out" || { cat "$T/out"; false; }'

chosen sweep-red
session "$T/yes"
check "$NAME: a red step is named with its log, and the session ends its record" \
  '[ "$RC" = 1 ] && grep -q "the full sweep: DIFFERS" "$(record)" && grep -q "nothing of a part is left" "$(record)" \
    && log=$(sed -n "s/^test: differs (exit 101); its log: //p" "$(its_record)") && [ -f "$log" ] && grep -qF "its log: $log" "$(record)" \
    || { cat "$T/out"; false; }'
check "$NAME: a red run covers nothing" 'listed owed || { cat "$T/out"; false; }'

chosen sweep-no-restic
session "$T/yes"
check "$NAME: a skipped step is said with its reason under what is not shown" \
  '[ "$RC" = 0 ] && sed -n "/^not shown:\$/,\$p" "$(record)" | grep -q "step reserve-engine: SKIPPED: restic is not on the PATH" \
    && grep -qx "no step differs; not shown: reserve-engine" "$(its_record)" || { cat "$T/out"; false; }'
check "$NAME: and the sweep stays owed" 'listed owed || { cat "$T/out"; false; }'

# Ctrl-C while it runs: the session in a process group of its own, which the stand-in signals.
chosen sweep-int
: > "$CALLS"
(ulimit -t 60; ulimit -f 20000
 export HOME="$HOME_DIR" TMPDIR="$TL/tmp" SESSION_TTY="$T/yes" SESSION_ROOT="$T/mac" SSH_CONNECTION='' SSH_TTY=''
 time_limit "$HANG_GUARD" sh "$REPO/ci/hand-test/session.sh" --any-os) < /dev/null > "$T/out" 2>&1
RC=$?
check "$NAME: a Ctrl-C in it is said at the terminal, its logs are kept and its temporary directory is gone" \
  '[ "$RC" = 1 ] && grep -q "^INTERRUPTED in: the full sweep" "$T/out" && [ -f "$(record)" ] && [ -n "$(its_tmp)" ] && [ ! -e "$(its_tmp)" ] \
    && grep -q "half a log" "$RECORDS"/steps-of-sweep-*/build.log && listed owed || { echo "exit $RC"; cat "$T/out"; false; }'

chosen sweep-no-target
session "$T/yes"
check "$NAME: linux-check alone skipped is said and leaves it covered" \
  '[ "$RC" = 0 ] && grep -q "step linux-check: SKIPPED" "$(record)" && listed covered || { cat "$T/out"; false; }'

# The build scripts' value comes before the kept path, and both before the file in Downloads.
fresh
KEPT=$HOME_DIR/procession-archives/profiles/pledge-holder-release.provisionprofile
mkdir -p "${KEPT%/*}" && echo profile > "$KEPT" && echo profile > "$HOME_DIR/named.provisionprofile"
printf 'holder_profile=%s\n' "$HOME_DIR/named.provisionprofile" > "$HOME_DIR/procession-archives/mac-release.values"
session "$T/yes"
check "the session takes the profile the build scripts' values name" \
  'called "--holder-profile $HOME_DIR/named.provisionprofile" || { cat "$T/out" "$CALLS"; false; }'
fresh
mkdir -p "${KEPT%/*}" && echo profile > "$KEPT"
session "$T/yes"
check "without that, the one at the kept path" 'called "--holder-profile $KEPT" || { cat "$T/out" "$CALLS"; false; }'

# -- the same commit again: nothing is owed but what this session does not run -----------------------------------------------------
session "$T/yes"
check "a second session runs nothing" '[ "$RC" = 0 ] && [ ! -s "$CALLS" ] || { cat "$T/out" "$CALLS"; false; }'
check "it names the records that cover" 'grep -q "covered  a person.s setup against the installed package: setup-" "$T/out"'

# -- a change of a hand script asks for nothing; a change of a property's code asks for that property alone ----------------------
echo "# changed" >> "$PH/window-run.sh"
commit script
session "$T/yes" --list
check "a changed hand script asks for no new run" '[ "$RC" = 0 ] && grep -q "A person is needed for nothing" "$T/out"'
echo two > "$REPO/crates/p-ledge/src/control_rules.rs"
commit rules
session "$T/yes"
check "a changed rule runs control and the two installed apps' admission, and of the package no checks: no window, no setup" \
  '[ "$RC" = 0 ] && order "control --phase build" "control --phase sign" "package --phase install" "package --phase app" \
    "package --phase preserve-app" "package --phase remove" "control --phase check" && ! called "package --phase checks" && ! ran window setup identity run app \
    || { cat "$T/out" "$CALLS"; false; }'
session "$T/yes" --list
check "the app phase's record covers the admission" \
  'grep -q "covered  a release.s pledge lets the installed app in.*: package-" "$T/out" || { cat "$T/out"; false; }'
check "and the preserve-app phase's record that of preserve's app" \
  'grep -q "covered  a release.s pledge answers the installed preserve.app.*: package-" "$T/out" || { cat "$T/out"; false; }'
echo two > "$REPO/crates/p-ledge/mac/dialog/window/Window.swift"
commit window
session "$T/yes" --list
check "a changed window owes its looks, and the setup and approval that show it" \
  'grep -q "owed     the window as a person sees it" "$T/out" && grep -q "owed     the window and the system" "$T/out" \
    && grep -q "covered  who a program is" "$T/out" && grep -q "covered  install and removal" "$T/out"'
check "--list calls nothing and writes no record" '[ ! -s "$CALLS" ]'
echo two > "$REPO/mac/apps/Sources/AppFrame/Frame.swift"
commit frame
session "$T/yes" --list
check "a changed frame of the app owes its two properties and no other of the app's code" \
  'grep -q "owed     pledge.s app compiles on a Mac" "$T/out" && grep -q "owed     pledge.s app as a person" "$T/out" && grep -q "covered  who a program is" "$T/out"'

# -- the withdrawal while a request waits: its step alone where its code alone changed ------------------------------------------
fresh
session "$T/yes"
echo two > "$REPO/crates/p-ledge/src/agents.rs"
commit agents
session "$T/yes" --list
check "a changed withdrawal owes its step and not the approval's, and says what the sweep shows" \
  'grep -q "owed     nothing_is_approved_after_a_withdrawal.*step probe-broker on Linux" "$T/out" && grep -q "covered  the window and the system" "$T/out" \
    && grep -q "a withdrawal while a request waits, with its keys 3" "$T/out" || { cat "$T/out"; false; }'
session "$T/yes"
check "the session runs that step alone against the installed package, with no window and no setup" \
  '[ "$RC" = 0 ] && order "package --phase install" "run --installed --steps 30a" "package --phase remove" && ! ran window setup \
    || { cat "$T/out" "$CALLS"; false; }'
session "$T/yes" --list
check "and its record covers it" 'grep -q "covered  nothing_is_approved_after_a_withdrawal" "$T/out" || { cat "$T/out"; false; }'

# -- keys that stay keep the package ------------------------------------------------------------------------------------------------
fresh
: > "$HOME_DIR/keys-stay"
session "$T/yes"
check "a setup that leaves keys ends the session with 1" '[ "$RC" = 1 ]'
check "its undo is tried while the person is there" 'order "setup --tag" "setup --undo"'
check "the package is not removed while keys are left" '! called "package --phase remove" && ! called "package --undo" && [ -e "$RECORDS/package.state" ]'
check "the other parts still run, and the record says what is left" \
  'called "window --steps" && grep -q "STILL THERE" "$(record)" && grep -q "the package: removal: keys of a part are left" "$(record)"'
session "$T/yes"
check "a session over what is left refuses" '[ "$RC" = 2 ] && grep -q -- "session.sh --undo" "$T/out" && [ ! -s "$CALLS" ]'
session "$T/yes" --undo
check "an undo that cannot retire the keys keeps the package" '[ "$RC" = 1 ] && ! called "package --undo"'
rm "$HOME_DIR/keys-stay"
session "$T/yes" --undo
check "--undo retires first and removes the package last" '[ "$RC" = 0 ] && order "setup --undo" "package --undo" || { cat "$T/out" "$CALLS"; false; }'

# -- refusals change nothing ----------------------------------------------------------------------------------------------------------
fresh
session "$T/no"
check "no to \"go on?\" runs nothing" '[ "$RC" = 2 ] && [ ! -s "$CALLS" ] && [ -z "$(ls "$RECORDS")" ]'
echo changed >> "$REPO/crates/p-ledge/src/backup.rs"
session "$T/yes"
check "changed tracked files refuse" '[ "$RC" = 2 ] && grep -q "not clean" "$T/out" && [ ! -s "$CALLS" ]'
g checkout -q -- crates
rm "$HOME_DIR/procession-archives/release-test/mac/release/"*.pkg
session "$T/yes"
check "a missing package refuses before anything runs" '[ "$RC" = 2 ] && [ ! -s "$CALLS" ]'

# -- a bundle without a backup does not ask for the setup again and again -------------------------------------------------------
fresh
session "$T/yes"
echo three > "$REPO/crates/p-ledge/src/backup.rs"
commit backup
rm "$HOME_DIR/Downloads/noa-lab.pledge"
cp "$ROOT/crates/p-ledge/contrib/kim-harbor.pledge" "$HOME_DIR/Downloads/"
session "$T/yes"
check "only preserve's key owed and a bundle without a backup: no setup, and it says why" \
  '! ran setup && grep -q "the bundle states no backup" "$(record)" || { cat "$T/out" "$CALLS"; false; }'

# -- the second candidate -----------------------------------------------------------------------------------------------------------
fresh
session "$T/yes" --rc 2
check "the second candidate runs sftp unattended and the helper inside the person's block" \
  '[ "$RC" = 0 ] && order "sftp --commit" "sudo -v" "package --phase install" "helper --commit" "package --phase remove" "helper --undo" \
    || { cat "$T/out" "$CALLS"; false; }'
check "it names the Full Disk Access entry a person removes" 'grep -q "Full Disk Access, remove the entry" "$T/out"'
check "the bound key service runs against the installed package, before it is removed" \
  'order "cargo build -p p-ledge --example bound-drive" "package --phase install" "bound --team ABCDE12345" "package --phase remove"'
session "$T/yes" --rc 2 --list
check "the records of both cover the bound key's two properties" \
  'grep -q "covered  whom pledge.s bound key service serves: bound-" "$T/out" && grep -q "covered  preserve.s bound key, kept from agent.sock: setup-" "$T/out"'

# -- preserve's first backup --------------------------------------------------------------------------------------------------------
target_kept() { mkdir -p "$HOME_DIR/Library/Application Support/pledge/backup" && echo '{}' > "$HOME_DIR/Library/Application Support/pledge/backup/site.json"; }
EVERY=appsetup,first,asks,schedule,account,pruned,app,appaccess,appcounts,appsettings,notify,loginitem,refusals,relay,xpctarget,form
fresh
session "$T/yes" --rc 2
check "without a backup target in the person's own pledge nothing of the first backup runs, and the record says why" \
  '[ "$RC" = 0 ] && ! ran first-backup && grep -q "your pledge keeps no backup target" "$(record)" || { cat "$T/out" "$CALLS"; false; }'
fresh
target_kept
: > "$HOME_DIR/pruned-waits"
session "$T/yes" --rc 2
check "with one it runs every property inside the person's block, before the package goes" \
  '[ "$RC" = 0 ] && order "cargo build -p p-reserve-core --features engine-rustic --example mac-probe" "sudo -v" "package --phase install" \
    "first-backup --only $EVERY --team ABCDE12345" "package --phase remove" || { cat "$T/out" "$CALLS"; false; }'
session "$T/yes" --list --rc 2
check "its record lines are read: what waits stays owed, the rest is covered" \
  'grep -q "owed     a pruned backup.*: no clean record of pruned" "$T/out" && grep -q "covered  the question before preserve.*first-backup-" "$T/out" \
    && grep -q "covered  a release never takes.*first-backup-" "$T/out" || { cat "$T/out"; false; }'
rm "$HOME_DIR/pruned-waits"
echo two > "$REPO/crates/p-reserve-core/src/sftp.rs"
commit sftp
session "$T/yes" --rc 2
check "a changed file runs the properties that are about it, and no other" \
  'called "first-backup --only first,account,pruned,refusals,relay --team" || { cat "$T/out" "$CALLS"; false; }'
fresh
target_kept
: > "$HOME_DIR/site-wrong-password"
session "$T/yes" --rc 2
check "the switch is named with its two commands where this session's first backup shows the site's path answering wrong-password, and the record is still the last line" \
  '[ "$RC" = 0 ] && grep -q "^Then, install this release.s package for keeps, in Terminal: sudo installer -pkg .*-target /$" "$T/out" \
    && grep -q "^Last, .*sh crates/p-reserve/mac/hand-test/switch-run.sh$" "$T/out" && [ -f "$(record)" ] || { cat "$T/out" "$CALLS"; false; }'
rm "$HOME_DIR/site-wrong-password"
fresh
target_kept
session "$T/yes" --rc 2
check "the switch is not named where the site's path did not answer wrong-password" \
  '[ "$RC" = 0 ] && ! grep -q "^Last, " "$T/out" || { cat "$T/out" "$CALLS"; false; }'
fresh
target_kept
mkdir -p "$HOME_DIR/Library/Application Support/p-reserve" && : > "$HOME_DIR/Library/Application Support/p-reserve/repository-password"
session "$T/yes" --rc 2
check "a repository password made before: preserve's app at setup is not run and stays owed, and the session says why" \
  'called "first-backup --only first," && ! called "appsetup" && grep -q "NOT run by this session: preserve.s app at setup" "$T/out" \
    && grep -q "repository password was made before" "$(record)" || { cat "$T/out" "$CALLS"; false; }'
session "$T/yes" --list --rc 2
check "it is not covered by that" 'grep -q "owed     preserve.s app at setup.*: no clean record of appsetup" "$T/out" || { cat "$T/out"; false; }'
fresh
target_kept
: > "$RECORDS/first-backup.state"
session "$T/yes" --rc 2
check "what the first backup left refuses a session" '[ "$RC" = 2 ] && ! ran first-backup'
session "$T/yes" --undo
check "--undo runs its undo" '[ "$RC" = 0 ] && called "first-backup --undo" || { cat "$T/out" "$CALLS"; false; }'

# -- a work directory left ------------------------------------------------------------------------------------------------------
NAME=session_names_a_work_directory_left
# left_line DIRECTORY SCRIPT: the line the session ends with for it.
left_line() { printf 'LEFT: %s ; remove it with: sh "%s" --undo' "$TL/tmp/$1" "$REPO/$2"; }
last_is() { [ "$(tail -n 1 "$T/out")" = "$(left_line "$@")" ]; }
for pair in "preserve-helper-hand-test crates/p-reserve/mac/hand-test/helper-run.sh helper" \
  "pledge-bound-hand-test crates/p-ledge/mac/hand-test/bound-run.sh bound" \
  "preserve-first-backup-hand-test crates/p-reserve/mac/hand-test/first-backup-run.sh first-backup" \
  "preserve-sftp-hand-test crates/p-reserve/mac/hand-test/sftp-run.sh sftp"; do
  set -- $pair
  dir=$1 script=$2 part_name=$3
  fresh
  mkdir "$T/tmp/$dir"
  session "$T/yes" --rc 2
  check "$NAME: $dir of an earlier run, at the refusal" '[ "$RC" = 2 ] && last_is "$dir" "$script" && [ ! -s "$CALLS" ] || { cat "$T/out"; false; }'
  : > "$HOME_DIR/dirs-stay"
  session "$T/yes" --undo
  check "$NAME: $dir, after an undo that did not remove it" '[ "$RC" = 1 ] && called "$part_name --undo" && last_is "$dir" "$script" || { cat "$T/out"; false; }'
  rm "$HOME_DIR/dirs-stay"
  session "$T/yes" --undo
  check "--undo removes $dir, and nothing is named" '[ "$RC" = 0 ] && [ ! -e "$T/tmp/$dir" ] && ! grep -q "^LEFT: " "$T/out" || { cat "$T/out"; false; }'
done
fresh
: > "$HOME_DIR/dirs-stay"
session "$T/yes" --rc 2
check "$NAME: at the end of a session, after the record's path" \
  '[ "$RC" = 1 ] && last_is preserve-sftp-hand-test crates/p-reserve/mac/hand-test/sftp-run.sh \
    && grep -qxF "$(left_line preserve-helper-hand-test crates/p-reserve/mac/hand-test/helper-run.sh)" "$T/out" \
    && [ -f "$(sed -n "/^the record, to send back:\$/{n;p;}" "$T/out")" ] || { cat "$T/out"; false; }'
rm "$HOME_DIR/dirs-stay"
rm -rf "${T:?}/tmp/preserve-helper-hand-test" "${T:?}/tmp/preserve-sftp-hand-test"

# -- against the real scripts -------------------------------------------------------------------------------------------------------
# has_option SCRIPT OPTION: the script's argument loop takes it.
has_option() { grep -qE "^ +$2\)" "$ROOT/$1"; }
PL=crates/p-ledge/mac/hand-test PR=crates/p-reserve/mac/hand-test
for pair in "$PL/package-run.sh --phase --tag --package --team --holder-profile --undo" "$PL/setup-run.sh --tag --bundle --undo" \
  "$PL/run.sh --installed --steps --undo" "$PL/window-run.sh --steps --target-dir --undo" "$PL/identity-run.sh --phase --identity --target-dir --undo" \
  "$PL/control-run.sh --phase --identity --target-dir --undo" "ci/hand-test/pty-check.sh --undo" \
  "$PL/bound-run.sh --team --identity --target-dir --log --undo" "$PL/app-run.sh --phase --target-dir --undo" "$PL/vpn-run.sh --app --tag --undo" \
  "$PR/helper-run.sh --commit --team --identity --target-dir --log --undo" "$PR/sftp-run.sh --commit --target-dir --log --undo" \
  "$PR/first-backup-run.sh --only --team --identity --target-dir --undo"; do
  script=${pair%% *}
  for option in ${pair#* }; do
    has_option "$script" "$option" || bad "$script has no option $option"
  done
done
ok "the options the driver passes were looked for in the real scripts"

# -- a limited record never stands for code it did not show ------------------------------------------------------------------------
# The holder's property: a whole record, and on top of it a limited run (run.sh --steps) whose steps include those the table names
# for each file that changed since. Stand-in records; the real run.sh is shown to write the lines read (above).
NAME=a_limited_record_never_stands_for_code_it_did_not_show
# rec_whole COMMIT STAMP [BAD]: BAD is a line a run that stopped has, beside the differences: 0 it writes all the same.
rec_whole() { printf 'commit of the run (HEAD): %s\n== the first signed run, step 1\n== result\n%sdifferences: 0\n' "$1" "${3:+$3
}" > "$RECORDS/first-approval-$2.log"; }
# rec_limited COMMIT STAMP STEPS [BAD]: BAD is a line the record has besides, and says the run was not clean.
rec_limited() {
  { printf 'commit of the run (HEAD): %s\nsteps: %s\n== the limited first signed run, step 1\n== result\n' "$1" "$3"
    for n in $(echo "$3" | tr ',' ' '); do echo "  | H$n: as expected"; done
    [ -z "${4:-}" ] || printf '%s\n' "$4"
    if [ -n "${4:-}" ]; then echo "differences: 1"; else echo "differences: 0"; fi; } > "$RECORDS/holder-steps-$2.log"
}
hold() { session "$T/yes" --list; sed -n 's/^ *\(covered\|owed\) *the key holder itself: .*/&/p' "$T/out"; }
holder_is() { hold | grep -q "^ *$1  *the key holder itself"; }
fresh
echo "# the commit the whole run saw" >> "$REPO/ci/neutral" && commit h0
B=$(g rev-parse HEAD)
echo two > "$REPO/crates/p-ledge/mac/src/Call.swift" && echo two > "$REPO/crates/p-ledge/mac/src/fake/Server.swift" && commit h1
C1=$(g rev-parse HEAD)
rec_whole "$B" 20260102T000100Z
check "$NAME: with a whole record and a change the table names (the fake beside it, built into no program), it says which steps are owed, the command and the minutes" \
  'holder_is owed && grep -q "owed above for steps 20,21,22 of its run alone, has a run of its own, about 9 minutes of a person.*sh hand-test/run.sh --steps 20,21,22\$" "$T/out" || { cat "$T/out"; false; }'
rec_limited "$C1" 20260102T000200Z 20,21,22
check "$NAME: a limited record of those steps at the changed commit counts, on top of the whole one" \
  'holder_is covered && ! grep -q "NOT run by this session: the key holder" "$T/out" || { cat "$T/out"; false; }'
rm -f "$RECORDS"/first-approval-*.log
check "$NAME: with no whole record it counts for nothing" 'holder_is owed && grep -q "no clean whole record" "$T/out" || { cat "$T/out"; false; }'
rec_whole "$B" 20260102T000100Z "STOPPED: interrupted in step H12"
check "$NAME: a whole record of a run that stopped counts for nothing, though it says differences: 0" 'holder_is owed && grep -q "no clean whole record" "$T/out" || { cat "$T/out"; false; }'
rec_whole "$B" 20260102T000100Z "  | H12: STOP: the keychain was not asked"
check "$NAME: nor does a whole record with a step that stopped" 'holder_is owed && grep -q "no clean whole record" "$T/out" || { cat "$T/out"; false; }'
rec_whole "$B" 20260102T000100Z

# The record does not stand for what was not shown: a clean one, each time spoiled in one way.
rec_limited "$C1" 20260102T000200Z 20,21
check "$NAME: a step of the union that the record does not name" 'holder_is owed || { cat "$T/out"; false; }'
rec_limited "$C1" 20260102T000200Z 20,21,22 "  | H21: differs: expected closed by stop"
check "$NAME: a difference in a named step makes it unclean" 'holder_is owed || { cat "$T/out"; false; }'
rec_limited "$C1" 20260102T000200Z 20,21,22 "  | H5: STOP: the keychain was not asked"
check "$NAME: a stop in the setup makes it unclean" 'holder_is owed || { cat "$T/out"; false; }'
rec_limited "$C1" 20260102T000200Z 20,21,22 "STOPPED: interrupted in step H22"
check "$NAME: a run that stopped before its named steps were run is unclean" 'holder_is owed || { cat "$T/out"; false; }'
{ printf 'commit of the run (HEAD): %s\n' "$C1"; echo "== the first signed run, step 20"; echo "steps: 20,21,22"; echo "== result"; echo "differences: 0"; } > "$RECORDS/holder-steps-20260102T000200Z.log"
check "$NAME: a record with the heading of a whole run is no limited one" 'holder_is owed || { cat "$T/out"; false; }'
rm -f "$RECORDS"/holder-steps-*.log

# A whole record on another line of commits: the limited record's commit does not descend from it.
g checkout -q -b elsewhere "$B" && echo side > "$REPO/crates/p-ledge/mac/src/Desk.swift" && commit side
SIDE=$(g rev-parse HEAD)
g checkout -q - && git -C "$REPO" branch -q -D elsewhere
rm -f "$RECORDS"/first-approval-*.log
rec_whole "$SIDE" 20260102T000100Z
rec_limited "$C1" 20260102T000200Z 20,21,22
check "$NAME: a record whose commit does not descend from the whole record's is not counted" 'holder_is owed || { cat "$T/out"; false; }'
rm -f "$RECORDS"/first-approval-*.log "$RECORDS"/holder-steps-*.log
rec_whole "$B" 20260102T000100Z

# A change after the limited run, and a limited run on top of another one.
rec_limited "$C1" 20260102T000200Z 20,21,22
echo two > "$REPO/crates/p-ledge/mac/src/Words.swift" && commit h2
C2=$(g rev-parse HEAD)
check "$NAME: a change of the holder's paths after the record's commit is not shown by it" \
  'holder_is owed && grep -q "steps 16,20,21,22,25 of its run alone" "$T/out" || { cat "$T/out"; false; }'
rec_limited "$C2" 20260102T000300Z 16,25
check "$NAME: a limited run built on another limited run covers only what changed since that one" 'holder_is owed || { cat "$T/out"; false; }'
rec_limited "$C2" 20260102T000300Z 16,20,21,22,25
check "$NAME: a limited run at the new commit with the whole union counts" 'holder_is covered || { cat "$T/out"; false; }'

# A changed file the table does not name asks for the whole run, whatever the record names.
echo two > "$REPO/crates/p-ledge/mac/src/Holder.swift" && commit h3
C3=$(g rev-parse HEAD)
rec_limited "$C3" 20260102T000400Z 16,20,21,22,25
check "$NAME: a changed file in no line of the table is shown by the whole run alone" \
  'holder_is owed && grep -q "no line of the table" "$T/out" && grep -q "has a run of its own, about 70 minutes of a person.*sh hand-test/run.sh\$" "$T/out" || { cat "$T/out"; false; }'

# What changed since the whole record is built into no program a person runs: nothing is owed.
rm -f "$RECORDS"/holder-steps-*.log "$RECORDS"/first-approval-*.log
rec_whole "$(g rev-parse HEAD)" 20260102T000600Z
echo three > "$REPO/crates/p-ledge/mac/src/fake/Server.swift" && commit h5
check "$NAME: a change of the fake alone owes nothing" 'holder_is covered && grep -q "built into no program a person runs" "$T/out" || { cat "$T/out"; false; }'


# writes SCRIPT WORDS: the script has the words the driver reads in its records.
writes() { grep -qF -- "$2" "$ROOT/$1" || bad "$1 does not write: $2"; }
for script in "$PL/package-run.sh" "$PL/setup-run.sh"; do
  writes "$script" "commit of this checkout: "
  writes "$script" "every step as expected, or to see"
done
writes "$PL/package-run.sh" 'part: $PHASE'
writes "$PL/package-run.sh" 'echo "$STEP: as expected"'
writes "$PL/package-run.sh" "INSTALLED"
writes "$PL/app-run.sh" 'say "part: $PHASE"'
writes "$PL/app-run.sh" "this record is for the commit "
writes "$PL/app-run.sh" "every step as expected or to see"
writes "$PL/app-run.sh" 'STATE=$RECORDS/pledge-app.state'
writes "$PL/vpn-run.sh" "commit of this checkout: "
writes "$PL/vpn-run.sh" 'if [ "$APP" = 1 ]; then echo "part: app"'
writes "$PL/vpn-run.sh" "every step as expected, or to see"
writes "$PL/vpn-run.sh" 'STATE=$RECORDS/vpn.state'
writes "$PL/run.sh" "commit of the run (HEAD): "
writes "$PL/run.sh" "differences: "
writes "$PL/run.sh" 'say "steps: $STEPS"'
writes "$PL/run.sh" 'RECORD=$RECORDS/holder-steps-'
writes "$PL/run.sh" 'say "STOPPED: $1"'
writes "$PL/run.sh" "NOT DONE (H: the first signed run, P: the first approval)"
writes "$PL/window-run.sh" 'rev-parse HEAD'
writes "$PL/window-run.sh" 'echo "$STEP: as expected"'
for script in "$PL/identity-run.sh" "$PL/control-run.sh"; do
  writes "$script" "every step as expected or to see"
  writes "$script" "begin 4 "
done
writes "ci/hand-test/pty-check.sh" 'echo "HEAD: '
writes "ci/hand-test/pty-check.sh" "every step as expected, or to see"
for script in "$PR/helper-run.sh" "$PR/sftp-run.sh" "$PL/bound-run.sh"; do
  writes "$script" "all checks as expected, for commit "
  writes "$script" 'note "HEAD:        '
done
writes "$PR/first-backup-run.sh" 'note "HEAD: $HEAD_COMMIT"'
writes "$PR/first-backup-run.sh" 'say "== result"'
writes "$PR/first-backup-run.sh" 'say "$p: $word"'
writes "$PR/first-backup-run.sh" 'say "the record, to send back:"'
writes "$PR/first-backup-run.sh" 'STATE=$RECORDS/first-backup.state'
writes "$PR/first-backup-run.sh" "EVERY=\"$(sed -n 's/^FIRST_BACKUP="\(.*\)"$/\1/p' "$ROOT/ci/hand-test/session.sh")\""
writes "$PL/setup-run.sh" "mac_backup_key_is_the_enrolled_bound_key"
writes "$PL/setup-run.sh" "name=bound_key_not_on_agent_sock"
writes "$PL/setup-run.sh" '; person $PERSON, site $SITE, broker $BROKER, vpn $VPN, backup $BACKUP'
writes "$PR/helper-run.sh" 'WORK%/}/preserve-helper-hand-test'
writes "$PR/sftp-run.sh" 'WORK%/}/preserve-sftp-hand-test'
writes "$PL/bound-run.sh" 'WORK%/}/pledge-bound-hand-test'
writes "$PR/first-backup-run.sh" 'WORK=${tmp%/}/preserve-first-backup-hand-test'
writes "ci/sweep/sweep.sh" 'echo "$name exit $rc"'
writes "ci/sweep/sweep.sh" 'echo "reserve-engine SKIPPED: '
writes "ci/sweep/sweep.sh" 'echo "linux-check SKIPPED: '
writes "ci/sweep/sweep.sh" 'git log --oneline -1'
ok "the lines the driver reads were looked for in the real scripts"

if [ "$FAILS" = 0 ]; then echo "session-test: all as expected"; exit 0; fi
echo "session-test: $FAILS failed"
exit 1
