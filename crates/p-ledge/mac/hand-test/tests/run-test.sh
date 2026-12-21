#!/bin/sh
# The flow of run.sh --installed, and of how a whole run finds its values, against stand-ins for the installed pledge, its
# key holder, ask-pledge, launchd, the keychain and the person's answers. It runs on any system with git, ssh-keygen and
# perl; it takes about three minutes. The copy of the script it runs has the installed paths and the terminal under
# the test's own directory. It shows nothing of macOS, of a window or a prompt, or of pledge: that is what the script is
# for. It shows which steps run and what they need, that no key but the run's own is retired, and what is left.
#   sh crates/p-ledge/mac/hand-test/tests/run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
# The Mac's own temporary directory (under /var/folders), which a Mac's `mktemp -d` takes whatever TMPDIR says: outside of $T.
U=$(mktemp -d "${TMPDIR:-/tmp}/run-test-user.XXXXXX") || exit 2
trap 'pkill -f "$T/" > /dev/null 2>&1; rm -rf "${T:?}" "${U:?}"' EXIT
# A signal ends the test through that trap too, so that no stand-in outlives a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 40 "$T/out" 2> /dev/null | sed 's/^/    | /'; fi; }

SYS=$T/sys
F=$T/fake
TREE=$T/repo/crates/p-ledge
mkdir -p "$TREE/mac/hand-test" "$TREE/doc" "$T/home/Downloads" "$T/stubs" "$F" "$SYS/usr/local/bin" "$SYS/usr/local/libexec/pledge" "$T/tmp"
quick_pauses "$T/stubs" || exit 2
moved() {
  sed -e "s#/usr/local#$SYS/usr/local#g" -e "s#^PATH=/usr/bin:#PATH=$T/stubs:/usr/bin:#" -e "s#^TTY=/dev/tty\$#TTY=$T/answers#" "$1" > "$2"
}
moved "$HERE/../run.sh" "$TREE/mac/hand-test/run.sh"
moved "$HERE/../../../doc/first-approval-on-a-mac.md" "$TREE/doc/first-approval-on-a-mac.md"
moved "$HERE/../../../doc/holder-for-a-mac.md" "$TREE/doc/holder-for-a-mac.md"
cp "$HERE/../found.sh" "$HERE/../holder-steps.table" "$TREE/mac/hand-test/"
. "$HERE/../found.sh"
export STANDIN_HELPERS=$HERE/../found.sh
printf 'target/\nbuild/\n' > "$T/repo/.gitignore"
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
COMMIT12=$(git -C "$T/repo" rev-parse --short=12 HEAD)
: > "$SYS/usr/local/libexec/pledge/pledge-dialog"
chmod +x "$SYS/usr/local/libexec/pledge/pledge-dialog"

stub() { cat > "$T/stubs/$1"; chmod +x "$T/stubs/$1"; }
stub uname <<'S'
#!/bin/sh
echo Darwin
S
stub sw_vers <<'S'
#!/bin/sh
echo 0.0
S
stub sudo <<S
#!/bin/sh
echo "\$*" >> "$F/sudo.log"
S
stub codesign <<S
#!/bin/sh
echo "\$*" >> "$F/codesign.log"
echo "\${*##* }: replacing existing signature"
S
for name in xcrun swiftc curl; do
  stub "$name" <<'S'
#!/bin/sh
exit 0
S
done
# launchd: every call is written down. A service of a hand check (de.example.*) is loaded where $F/agent.LABEL names the program
# it runs; any other label is the package's, loaded, and runs the package's holder.
stub launchctl <<S
#!/bin/sh
echo "\$*" >> "$F/launchctl.log"
label=\${2##*/}
case "\$1:\$label" in
  print:de.example.*) [ -e "$F/agent.\$label" ] || exit 113; printf '\tprogram = %s\n' "\$(cat "$F/agent.\$label")"; exit 0 ;;
  print:*) printf '\tprogram = %s\n' "$SYS/usr/local/libexec/pledge/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"; exit 0 ;;
  bootout:de.example.*) rm -f "$F/agent.\$label"; exit 0 ;;
esac
exit 0
S
stub security <<'S'
#!/bin/sh
case "$1" in
  find-identity) echo '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Developer ID Application: Test (TESTTEAM00)"' ;;
  cms) cat "$4" ;;
  *) echo "The specified item could not be found in the keychain."; exit 44 ;;
esac
S
# No key holder of the stand-ins is a process unless the test starts one. A real pgrep would take another test's or
# session's command line that names one for it.
# A pattern that names this test's directory goes to the real pgrep. The broad one of the check before a run sees the key
# holders that run under the test's directory, the package's stand-in among them, and no other of the account.
stub pgrep <<S
#!/bin/sh
plain=\$(printf '%s' "\$*" | tr -d '\\\\')
case "\$plain" in
  *pledge-key-holder*)
    case "\$plain" in *"$T/"*) exec /usr/bin/pgrep "\$@" ;; esac
    exec /usr/bin/pgrep -f "^$T/.*pledge-key-holder" ;;
  *pledge-dialog*) [ -e "$F/window" ] ;;
  *) exec /usr/bin/pgrep "\$@" ;;
esac
S
# The key holder's tool of the first signed run, as the page's `make drive` makes it: it keeps its keys in a file beside it,
# lists them as the real one does and signs nothing. STUB_SLOW=1: the call with a timeout says that it was closed too early.
cat > "$T/drive" <<'S'
#!/bin/sh
keys=$(cd "$(dirname "$0")" && pwd -P)/keys
touch "$keys"
case "$1" in
  list)
    echo "version 1, asks: true"
    n=0
    while read -r purpose account; do
      if [ "$purpose" = automatic ]; then protection="protection none"; else protection="protection presence"; fi
      echo "$n: $purpose, $protection"
      echo "    ecdsa-sha2-nistp256 AAAA$n"
      echo "    keychain account $account"
      n=$((n + 1))
    done < "$keys" ;;
  create)
    account=$(printf '%064d' "$(($(wc -l < "$keys") + 1))")
    echo "$2 $account" >> "$keys"
    echo "made"
    echo "ecdsa-sha2-nistp256 AAAA"
    echo "keychain account $account" ;;
  sign)
    case "$*" in
      *"--timeout 5000"*) if [ -n "${STUB_SLOW:-}" ]; then echo "after 1.2 s: closed at the deadline"; else echo "after 5.2 s: closed at the deadline"; fi ;;
      *"--stop-after 3000"*) echo "stop"; echo "after 3.2 s: closed by stop" ;;
      *"--stop-after 0"*) echo "after 0.0 s: closed by stop" ;;
      *) echo "done, a signature of 100 bytes" ;;
    esac ;;
  retire)
    sed "$(($2 + 1))d" "$keys" > "$keys.new"; mv "$keys.new" "$keys"
    echo "done" ;;
esac
S
# make: `make clean` and `make -C DIR clean` take the build away; `make drive`, `make program` and `make agent` make what the page says.
stub make <<S
#!/bin/sh
case "\$1" in
  -C) [ "\$3" != clean ] || rm -rf "\${2:?}/build" ;;
  clean) rm -rf build ;;
  drive) mkdir -p build && cp "$T/drive" build/pledge-key-holder-drive && chmod +x build/pledge-key-holder-drive && echo "swiftc drive" ;;
  program)
    mkdir -p build/pledge-key-holder.app/Contents/MacOS && : > build/pledge-key-holder.entitlements
    echo "wrote build/pledge-key-holder.app and build/pledge-key-holder.entitlements" ;;
  agent) mkdir -p build && : > "build/\${2#HOLDER_ID=}.asking.plist" ;;
esac
exit 0
S
# The real pkill is reached only by a pattern that names this test's own directory (a stand-in serving there; the script
# escapes the dots of the path for the pattern, which the test sets aside to compare). Any other pattern (the person's key
# holder, a window of their pledge) ends nothing: it is written down and refused.
stub pkill <<S
#!/bin/sh
plain=\$(printf '%s' "\$*" | tr -d '\\\\')
case "\$plain" in
  *pledge-dialog*) echo "\$*" > "$F/killed" ;;
  *"$T/"*) exec /usr/bin/pkill "\$@" ;;
  *) echo "\$*" >> "$F/pkill-refused"; exit 1 ;;
esac
S
# mktemp as a Mac's: `mktemp -d` with no template makes the directory in the user's temporary directory, not in TMPDIR.
stub mktemp <<S
#!/bin/sh
[ "\$*" = -d ] || exec /usr/bin/mktemp "\$@"
exec /usr/bin/mktemp -d "$U/tmp.XXXXXX"
S
# cargo makes ask-pledge, and nothing else; STUB_NO_BUILD=1 fails.
stub cargo <<S
#!/bin/sh
[ "\$1" != --version ] || { echo "cargo 1.91.0"; exit 0; }
echo "\$*" >> "$F/cargo.log"
[ "\${STUB_NO_BUILD:-0}" = 0 ] || exit 101
mkdir -p target/release/examples && cp "$T/ask-pledge" target/release/examples/ask-pledge
echo "    Finished release"
S
# ask-pledge: step 24 waits for a touch (STUB_EARLY=1: its time is up at once), 28 expires, 29 waits for the window's end,
# 30a for the withdrawal of the delegation.
cat > "$T/ask-pledge" <<S
#!/bin/sh
. "\$STANDIN_HELPERS"
case "\$*" in
  *"--deadline 600"*)
    echo "submitted: hand check of probe on mac.example, rated internal"
    [ "\${STUB_EARLY:-0}" = 0 ] || { echo "after 0.1 s: expired"; exit 4; }
    # The touch comes when the script asks for it, after its questions.
    hang_wait 'grep -q "^Now touch" "$T/out"' 
    echo "after 6.0 s: approved: a confirmed approval, verified with ssh-keygen" ;;
  *"--deadline 20"*) echo "after 20.0 s: expired"; exit 4 ;;
  *"--deadline 60"*)
    # It ends once the window's program was ended and the serving pledge has said so.
    hang_wait '[ -e "$F/said" ]' 
    echo "after 10.0 s: refused: unavailable"; exit 4 ;;
  *"--deadline 90"*)
    echo "submitted: hand check of probe on mac.example, rated internal"
    # It ends once the script has asked pledge to withdraw: refused where that withdrew, expired where it did not.
    hang_wait '[ -e "$F/withdraw-asked" ]' 
    [ -e "$F/withdrawn" ] || { echo "after 90.0 s: expired"; exit 4; }
    echo "after 10.1 s: refused: delegation-withdrawn"; exit 4 ;;
esac
S
chmod +x "$T/ask-pledge"
# The installed pledge. \$F/holder is the key holder's group: every pledge of the account lists all of it.
cat > "$SYS/usr/local/bin/pledge" <<S
#!/bin/sh
[ "\$1" != --version ] || { echo "pledge 0.1.0 (release release-9.9, built from \${STUB_COMMIT:-$COMMIT12})"; exit 0; }
words="\$*"
state=''
while [ "\$#" -gt 0 ]; do [ "\$1" != --state-dir ] || state=\$2; shift; done
set -- \$words
case "\$1 \$2" in
  "serve "*)
    echo "\$\$" > "$F/serve.pid"
    echo "pledge: use these directories with every command:"
    if [ "\${STUB_FILES:-0}" = 0 ]; then echo "pledge: the keys are held by the key holder built into this release, and a presence check is its prompt."
    else echo "pledge: WARNING: keys in files"; fi
    echo "pledge: serving. SSH agent socket: \$state/agent.sock"
    said=0
    . "\$STANDIN_HELPERS"
    say_end() {
      if [ "\$said" = 0 ] && [ -e "$F/killed" ]; then echo "pledge: the dialog program ended without an answer"; : > "$F/said"; said=1; fi
    }
    stand_while 'say_end; [ -d "$F" ]' ;;
  "keys create")
    [ "\$3" != "\${STUB_NO_KEY:-}" ] || { echo "pledge keys: unavailable"; exit 1; }
    echo "\$3 SHA256:run+\$3/1" >> "$F/holder"; echo "SHA256:run+\$3/1" >> "\$state/own-keys.json"
    echo "ecdsa-sha2-nistp256 AAAA pledge \$3" ;;
  "keys list")
    case "\$words" in *"--format json"*) echo '{"keys":[]}'; exit 0 ;; esac
    while read -r purpose fp; do
      stands=not-own; ! grep -qxF "\$fp" "\$state/own-keys.json" 2> /dev/null || stands=usable
      printf '%-7s %s  ecdsa-sha2-nistp256 AAAA\n        presence, %s\n' "\$purpose" "\$fp" "\$stands"
    done < "$F/holder" ;;
  "keys retire")
    [ "\${STUB_NO_RETIRE:-0}" = 0 ] || { echo "pledge keys: presence-denied"; exit 1; }
    echo "\$3" >> "$F/retired"
    grep -vF " \$3" "$F/holder" > "$F/holder.new"; mv "$F/holder.new" "$F/holder" ;;
  "agents start") echo "pledge: delegation SHA256:d valid until tomorrow" ;;
  "agents list") echo "active    SHA256:d+/1  until tomorrow  groups [\\"admins\\"]" ;;
  # STUB_NO_WITHDRAW=1: pledge says it withdrew and the request goes on waiting.
  "agents withdraw") [ "\${STUB_NO_WITHDRAW:-0}" != 0 ] || echo "\$3" > "$F/withdrawn"; : > "$F/withdraw-asked" ;;
esac
S
chmod +x "$SYS/usr/local/bin/pledge"

RUN=$TREE/mac/hand-test/run.sh
RECORDS=$T/home/procession-archives/hand-checks
STATE=$RECORDS/installed-approval.state
# The test's calendar: a record's name holds the second it was begun in. Each look at it is one second later, so no two
# runs share a record.
cat > "$T/stubs/date" <<STUB
#!/bin/sh
if [ "\$*" = "-u +%Y%m%dT%H%M%SZ" ]; then
  n=\$((\$(cat "$T/calendar" 2> /dev/null || echo 0) + 1)); echo "\$n" > "$T/calendar"
  printf '20261211T%06dZ\\n' "\$n"
else
  exec /bin/date "\$@"
fi
STUB
chmod +x "$T/stubs/date"
# go ARGS: a fresh holder with one key of the person's own, and a person who answers y to everything.
fresh() {
  rm -f "${F:?}"/*
  echo "confirmed SHA256:the+persons/own" > "$F/holder"
}
# with NAME=VALUE COMMAND...: COMMAND with that one variable set, in a subshell. A setting before a call of a function
# (`NAME=VALUE go ...`) stays set after the call in the sh of a Mac (bash 3.2 in POSIX mode), and so reaches every later
# case; in the sh of the guest it does not, so only a Mac shows the difference.
with() { ( export "$1"; shift; "$@" ); }
go() {
  n=0; : > "$T/answers"; while [ "$n" -lt 60 ]; do echo y >> "$T/answers"; n=$((n + 1)); done
  HOME=$T/home TMPDIR=$T/tmp SSH_CONNECTION='' PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1 < /dev/null
}
persons_stays() { grep -q 'the+persons' "$F/holder" && ! grep -q 'the+persons' "$F/retired" 2> /dev/null; }
retired() { cat "$F/retired" 2> /dev/null | sort | tr '\n' ' '; }
no_directory() { ! ls -d "$T"/tmp/tmp.* > /dev/null 2>&1; }
no_serve() { ! /usr/bin/pgrep -f "$SYS/usr/local/bin/pledge serve" > /dev/null 2>&1; }
steps() { sed -n 's/^== the first approval against the installed package, step //p' "$T/out" | tr '\n' ' '; }
ALL_OWN="SHA256:run+automatic/1 SHA256:run+confirmed/1 SHA256:run+delegation/1 "

fresh; go --installed; rc=$?
check "steps 24, 28, 29 and 30a alone, with no value: every step as expected, exit 0" \
  'test "$rc" -eq 0 && test "$(steps)" = "24 28 29 30a " && grep -q "^differences: 0" "$T/out"'
check "step 30a withdraws the delegation the list names" 'test "$(cat "$F/withdrawn")" = "SHA256:d+/1"'
check "step 24 is asked about while the request waits, and the touch comes after" \
  'grep -q "^Now touch" "$T/out" && ! grep -q "ended before the questions" "$T/out"'
check "nothing is signed or installed, and only ask-pledge is built" \
  '! test -e "$F/sudo.log" && ! test -e "$F/codesign.log" && test "$(cat "$F/cargo.log")" = "build --release -p p-ledge --example ask-pledge"'
check "the window's program of the package is the one ended, and only a child of the run's own pledge serve" \
  'test "$(cat "$F/killed")" = "-P $(cat "$F/serve.pid") -f libexec/pledge/pledge-dialog"'
check "the three keys of the run are retired and the person's is not" 'test "$(retired)" = "$ALL_OWN" && persons_stays'
check "nothing is left: no state, no directory, no pledge serve" '! test -e "$STATE" && no_directory && no_serve'

fresh; go --installed --steps 30a; rc=$?
check "step 30a alone: its keys are made and retired, and no other step runs" \
  'test "$rc" -eq 0 && test "$(steps)" = "30a " && test "$(retired)" = "$ALL_OWN" && persons_stays && ! test -e "$F/killed" && ! test -e "$STATE"'
fresh; with STUB_NO_WITHDRAW=1 go --installed --steps 30a; rc=$?
check "a request that goes on waiting after the withdrawal differs" \
  'test "$rc" -eq 1 && grep -q "differs: expected \"refused: delegation-withdrawn\"" "$T/out" && ! test -e "$STATE"'
fresh; go --installed --steps 30a,24; rc=$?
check "a step list out of order is refused before anything is made" \
  'test "$rc" -eq 2 && grep -q "steps takes steps of 24,28,29,30a" "$T/out" && ! grep -q run+ "$F/holder"'

fresh; with STUB_EARLY=1 go --installed; rc=$?
check "a request that ends before the questions are answered differs" \
  'test "$rc" -eq 1 && grep -q "differs: the request ended before the questions" "$T/out" && persons_stays && ! test -e "$STATE"'

fresh; with STUB_COMMIT=000000000000 go --installed; rc=$?
check "an installed pledge of another commit: stopped before a key is made" \
  'test "$rc" -eq 1 && grep -q "not built from this checkout" "$T/out" && ! grep -q run+ "$F/holder"'
fresh; with STUB_FILES=1 go --installed; rc=$?
check "a pledge that does not hold its keys in the release's holder: no key is made" \
  'test "$rc" -eq 1 && grep -q "no key is made" "$T/out" && ! grep -q run+ "$F/holder" && no_serve && no_directory'
fresh; : > "$F/window"; go --installed; rc=$?
check "a window of pledge already open: stopped" 'test "$rc" -eq 1 && grep -q "a window of pledge is open" "$T/out" && ! test -e "$F/killed"'

fresh; with STUB_NO_KEY=automatic go --installed; rc=$?
check "a key that is not made: stopped, the two made are retired and no other" \
  'test "$rc" -eq 1 && grep -q "a key was not made" "$T/out" && test "$(retired)" = "SHA256:run+confirmed/1 SHA256:run+delegation/1 " && persons_stays && ! test -e "$STATE"'

fresh; with STUB_NO_RETIRE=1 go --installed; rc=$?
check "keys that are not retired: said as still there, the state kept" \
  'test "$rc" -eq 1 && grep -q "STILL THERE" "$T/out" && test -f "$STATE" && ! test -e "$F/retired" && no_serve'
go --installed
check "a new run is refused until the undo" 'grep -q "run.sh --undo" "$T/out" && ! test -e "$F/retired"'
# The run's directory is lost, and with it the list of what was its own: what the run wrote down when it made them.
rm -rf "$T"/tmp/tmp.*
go --undo; rc=$?
check "undo without the run's directory retires what the run wrote down, and the person's key stays" \
  'test "$rc" -eq 0 && test "$(retired)" = "$ALL_OWN" && persons_stays && ! test -e "$STATE" && no_directory && no_serve'

# A whole run takes no value either: team, identity, CALLER_ID and profile are found. It ends at the build.
profile() {
  printf '<plist><dict>\n\t<key>com.apple.application-identifier</key>\n\t<string>%s</string>\n</dict></plist>\n' "$1" > "$2"
}
profile TESTTEAM00.de.c-it-work.procession.pledge.holder "$T/home/Downloads/release.provisionprofile"
profile TESTTEAM00.de.example.hand.holder "$T/home/Downloads/hand checks.provisionprofile"
fresh; with STUB_NO_BUILD=1 go; rc=$?
check "a whole run finds the commit, the identity, CALLER_ID and the profile of the hand checks" \
  'test "$rc" -eq 1 && grep -q "^CALLER_ID: de.example.hand\$" "$T/out" && grep -q "^team: TESTTEAM00" "$T/out" && grep -q "provisioning profile: .*hand checks.provisionprofile" "$T/out" && grep -q "pledge does not build" "$T/out" && ! grep -q "^Type " "$T/out"'


# -- the first signed run, limited to the steps a change owes ---------------------------------------------------------------
# The tool of the stand-ins keeps its keys in a file and signs nothing: this shows what the script runs, in what order, what its
# record says of itself and what it leaves; whether the holder does what the page says, only a Mac shows.
# limited ARGS: a person who answers y at each step, none to the question where the keychain asked, no to the one about a dialog.
limited() {
  # One answer for each named step and for step 40, which each ask the person to go on.
  n=$(( $(printf '%s' "${2:-}" | tr ',' '\n' | wc -l) + 2 ))
  { while [ "$n" -gt 0 ]; do echo y; n=$((n - 1)); done; echo none; echo no; } > "$T/answers"
  HOME=$T/home TMPDIR=$T/tmp SSH_CONNECTION='' PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1 < /dev/null
}
LIMITED_RECORDS() { ls "$RECORDS"/holder-steps-*.log 2> /dev/null; }
steps_run() { sed -n 's/^== the limited first signed run, step //p' "$(LIMITED_RECORDS | tail -n 1)" | tr '\n' ' '; }
NAME=a_limited_run_runs_only_its_setup_its_steps_and_its_undo
holder_at() {
  mkdir -p "$(dirname "$1")" && { [ -e "$1" ] || ln -s "$(command -v sleep)" "$1"; } && ("$1" 600 > /dev/null 2>&1 &)
}
holder_alive() { /usr/bin/pgrep -f "^$1" > /dev/null 2>&1; }
OWN_HOLDER=$TREE/mac/build/pledge-key-holder.app/Contents/MacOS/pledge-key-holder
RELEASE_HOLDER=$SYS/usr/local/libexec/pledge/pledge-key-holder.app/Contents/MacOS/pledge-key-holder
rm -f "$RECORDS"/holder-steps-*.log
fresh; holder_at "$RELEASE_HOLDER"; limited --steps 20,21,22; rc=$?
check "$NAME: the setup the steps need, the named steps and the undo, in that order, and nothing of the first approval" \
  'test "$rc" -eq 0 && test "$(steps_run)" = "1 1a 5 B 10 11 12 20 21 22 40 41 44 45 46 " && ! grep -q "first approval" "$(LIMITED_RECORDS)" \
    && ! test -e "$F/cargo.log" && ! test -e "$F/sudo.log" && grep -q "^differences: 0\$" "$T/out"'
check "$NAME: the record names its steps and carries no heading of a whole run" \
  'test "$(grep -c "^steps: 20,21,22\$" "$(LIMITED_RECORDS)")" = 1 && ! grep -q "^== the first signed run" "$(LIMITED_RECORDS)" \
    && test "$(sed -n "\$p" "$(LIMITED_RECORDS)" | head -n 1)" = "$(LIMITED_RECORDS)"'
check "$NAME: it signs the holder and the tool once each, and goes beside the package's holder, which it leaves running" \
  'test "$(wc -l < "$F/codesign.log" | tr -d " ")" = 2 && holder_alive "$RELEASE_HOLDER" && ! test -e "$F/pkill-refused" \
    && grep -q "a holder of another program runs" "$T/out" && ! grep -q "^bootout .*de.c-it-work" "$F/launchctl.log"'
check "$NAME: nothing of it is left" '! test -e "$RECORDS/first-approval.state" && ! test -d "$TREE/mac/build" && no_directory && no_serve'
holder_stop() { /usr/bin/pkill -f "^$1" > /dev/null 2>&1; }
holder_stop "$RELEASE_HOLDER"

fresh; limited --steps 23; rc=$?
check "$NAME: a step the table does not name is refused before anything is made" \
  'test "$rc" -eq 2 && grep -q "steps takes steps of 16,20,21,22,25, in that order: 23" "$T/out" && ! test -e "$F/codesign.log"'
fresh; limited --steps 22,20; rc=$?
check "$NAME: steps out of order are refused" 'test "$rc" -eq 2 && ! test -e "$F/codesign.log"'
fresh; with STUB_SLOW=1 limited --steps 20; rc=$?
check "$NAME: a step that differs ends the run with the undo done, and the record says so" \
  'test "$rc" -eq 1 && grep -q "^ *| H20: differs" "$(LIMITED_RECORDS | tail -n 1)" && grep -q "^steps: 20\$" "$(LIMITED_RECORDS | tail -n 1)" \
    && ! test -d "$TREE/mac/build" && no_directory'

# -- the undo of a whole run, and what a run refuses: it ends and removes only what it made ---------------------------------
# A key holder that runs: a link to sleep under that path, so that its command line starts with the path, as a holder
# that launchd started has it. A link, not a copy: a Mac ends a copy of one of its programs at its start. The sleep ends
# by itself after 600 s; the trap at the top ends every such process under this test's directory at every exit.
WHOLE_STATE=$RECORDS/first-approval.state
# What a whole run that stopped has written down. A later undo reads it.
whole_state() {
  mkdir -p "$RECORDS"
  {
    printf "CALLER_ID='%s'\nTEAM='TESTTEAM00'\nIDENTITY='0123456789ABCDEF0123456789ABCDEF01234567'\n" "$1"
    printf "R=''\nT=''\nACCOUNT=''\nPLANTED=''\nKEYS_H='0'\nKEYS_P='0'\nPLANT_ACCOUNT='0'\nPLANT_KEY='0'\n"
    printf "LIB_MADE='0'\nLIBEXEC_WAS='1'\nPART='the first signed run'\nMAC_SAVED='%s'\n" "$2"
  } > "$WHOLE_STATE"
}
loaded_as() { echo "$2" > "$F/agent.$1.holder.$3"; }
ended_services() { grep -c '^bootout .*de\.example\.hand\.holder' "$F/launchctl.log" 2> /dev/null; }
MAC_OF_TEST=$(cd "$TREE/mac" && pwd -P)

# A holder of the release's path runs, and so does the run's own, from the build of the checkout. The undo ends the run's and
# its two services, and leaves the release's.
fresh; holder_at "$OWN_HOLDER"; holder_at "$RELEASE_HOLDER"
loaded_as de.example.hand "$OWN_HOLDER" asking; loaded_as de.example.hand "$OWN_HOLDER" automatic
whole_state de.example.hand "$MAC_OF_TEST"
go --undo; rc=$?
NAME=a_hand_run_ends_and_removes_only_what_it_made
check "$NAME: the undo ends the holder of the run's build and a holder of the release's path survives it" \
  'test "$rc" -eq 0 && ! holder_alive "$OWN_HOLDER" && holder_alive "$RELEASE_HOLDER" && ! test -e "$WHOLE_STATE"'
check "$NAME: only a pattern that names the run's build is given to pkill" \
  '! test -e "$F/pkill-refused" && ! test -d "$TREE/mac/build"'
check "$NAME: both services of the run are booted out" 'test "$(ended_services)" = 2'

# The state names a service whose label is the release's: the service is the package's, it runs the package's program, and
# the undo neither boots it out nor calls anything of the run's.
fresh; holder_at "$RELEASE_HOLDER"
whole_state de.c-it-work.procession.pledge "$MAC_OF_TEST"
go --undo; rc=$?
check "$NAME: a service with the release's label that runs the package's program is not booted out" \
  'test "$rc" -eq 0 && ! grep -q "^bootout" "$F/launchctl.log" && holder_alive "$RELEASE_HOLDER" && grep -q "stays as it is" "$T/out"'

# An undo from another checkout of what this one made ends nothing.
fresh; holder_at "$OWN_HOLDER"; loaded_as de.example.hand "$OWN_HOLDER" asking
whole_state de.example.hand "$T/another/checkout/crates/p-ledge/mac"
go --undo; rc=$?
check "$NAME: an undo from another checkout than the run's is refused and ends nothing" \
  'test "$rc" -eq 1 && grep -q "this run was made in $T/another/checkout" "$T/out" && holder_alive "$OWN_HOLDER" && test -e "$F/agent.de.example.hand.holder.asking" && test -e "$WHOLE_STATE"'
holder_stop "$OWN_HOLDER"
rm -f "$WHOLE_STATE"

# CALLER_ID of the release: refused at the argument, in the environment and at the prompt, before anything is made.
fresh
go --caller-id de.c-it-work.procession.pledge; rc=$?
check "$NAME: --caller-id of the release is refused before anything is made" \
  'test "$rc" -eq 2 && grep -q "is the release.s" "$T/out" && ! test -e "$WHOLE_STATE" && ! test -e "$F/launchctl.log"'
fresh
with CALLER_ID=DE.c-it-work.procession.Pledge go; rc=$?
check "$NAME: CALLER_ID of the release in the environment is refused, in any case" 'test "$rc" -eq 2 && grep -q "is the release.s" "$T/out"'
fresh
n=0; { echo de.c-it-work.procession.pledge; while [ "$n" -lt 60 ]; do echo y; n=$((n + 1)); done; } > "$T/answers.release"
asked() { HOME=$T/home TMPDIR=$T/tmp SSH_CONNECTION='' PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1 < /dev/null; }
cp "$T/answers.release" "$T/answers"
asked --profile "$T/home/Downloads/hand checks.provisionprofile" --team TESTTEAM00 --identity 0123456789ABCDEF0123456789ABCDEF01234567; rc=$?
check "$NAME: CALLER_ID of the release typed at the prompt is refused" \
  'test "$rc" -eq 1 && grep -q "is the release.s" "$T/out" && grep -q "NOT DONE: nothing was run" "$T/out" && ! grep -q "^CALLER_ID: de\\." "$T/out"'

if [ "$FAILS" -eq 0 ]; then echo "all checks passed"; exit 0; fi
echo "$FAILS checks failed"
exit 1
