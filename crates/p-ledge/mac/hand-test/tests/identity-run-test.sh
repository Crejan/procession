#!/bin/sh
# The flow of identity-run.sh, against stand-ins for cargo, codesign, security and the example it builds. It runs on any
# system. It shows nothing of Security.framework, libproc or macOS: what those say is what the script is for. It shows that
# the script compares what the example prints with the words it expects, says where they differ, refuses what it must
# refuse and takes away what it made.
#   sh crates/p-ledge/mac/hand-test/tests/identity-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
SCRIPT=$HERE/../identity-run.sh
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/identity-run-test.XXXXXX") || exit 2
trap 'rm -rf "$T"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

# A checkout the script can look at: a git repository with the script in its place.
mkdir -p "$T/repo/crates/p-ledge/mac/hand-test" "$T/home" "$T/stubs"
cp "$SCRIPT" "$HERE/../found.sh" "$T/repo/crates/p-ledge/mac/hand-test/"
. "$HERE/../found.sh" || exit 2
export STANDIN_HELPERS=$HERE/../found.sh
echo one > "$T/repo/tracked"
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
IDENTITY=0123456789ABCDEF0123456789ABCDEF01234567

# The example: what it prints is what the script expects of a Mac, said by a shell script. STUB_BAD=1 makes `dev` say it is
# not worth a decision that lasts.
cat > "$T/stubs/example" <<'EXAMPLE'
#!/bin/sh
v=$(basename "$0")
ID=de.c-it-work.procession.identity-check
reach=generally
case "$v" in
  adhoc) line="hop 0 pid=1 signing=ad-hoc team=- identifier=$ID.adhoc hash=aa runtime=no valid=yes debugged=no letting-in=- path=$0"
         name="adhoc:aa:$0" ;;
  dev) line="hop 0 pid=1 signing=developer-id team=TESTTEAM00 identifier=$ID.dev hash=bb runtime=yes valid=yes debugged=no letting-in=- path=$0"
       name="signed:TESTTEAM00:$ID.dev"
       [ "${STUB_BAD:-0}" = 0 ] || reach='once (it is signed without the hardened runtime)' ;;
  plain) line="hop 0 pid=1 signing=developer-id team=TESTTEAM00 identifier=$ID.plain hash=cc runtime=no valid=yes debugged=no letting-in=- path=$0"
         name="signed:TESTTEAM00:$ID.plain"; reach='once (it is signed without the hardened runtime)' ;;
  open) line="hop 0 pid=1 signing=developer-id team=TESTTEAM00 identifier=$ID.open hash=dd runtime=yes valid=yes debugged=no letting-in=com.apple.security.get-task-allow path=$0"
        name="signed:TESTTEAM00:$ID.open"; reach='once (a debugger or an entitlement lets other code into it)' ;;
  other) line="hop 0 pid=1 signing=developer-id team=TESTTEAM00 identifier=$ID.other hash=ee runtime=yes valid=yes debugged=no letting-in=- path=$0"
         name="signed:TESTTEAM00:$ID.other" ;;
  *) line="hop 0 pid=1 signing=unsigned team=- identifier=- hash=- runtime=no valid=no debugged=no letting-in=- path=$0"
     name="$0"; reach='once (it is not signed, so its path says nothing about what runs)' ;;
esac
case "$1" in
  self) echo "$line"; echo "reaches-launchd yes"; echo "who reach=$reach lower=- name=$name" ;;
  child) echo "hop 0 pid=2 signing=apple team=- identifier=com.apple.sleep hash=ff runtime=no valid=yes debugged=no letting-in=- path=/bin/sleep"
         echo "$line" | sed 's/^hop 0/hop 1/'; echo "reaches-launchd yes"; echo "who reach=$reach lower=apple:com.apple.sleep name=$name" ;;
  pid) echo "hop 0 pid=$2 signing=apple team=- identifier=com.apple.sleep hash=ff runtime=no valid=yes debugged=no letting-in=- path=/bin/sleep"
       echo "reaches-launchd yes"; echo "who reach=once (it is a tool of Apple's and no program above it qualifies) lower=- name=apple:com.apple.sleep" ;;
esac
EXAMPLE
chmod +x "$T/stubs/example"

# cargo makes the example where --target-dir says; codesign signs nothing and says the team of a display; security lists the
# identity; git is the real one.
cat > "$T/stubs/cargo" <<'CARGO'
#!/bin/sh
dir=''
while [ "$#" -gt 0 ]; do [ "$1" = --target-dir ] && dir=$2; shift; done
mkdir -p "$dir/debug/examples" && cp "$(dirname "$0")/example" "$dir/debug/examples/program-identity"
CARGO
cat > "$T/stubs/codesign" <<'CODESIGN'
#!/bin/sh
case "$1" in
  --display) echo "Identifier=x"; echo "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+1 location=embedded"; echo "TeamIdentifier=TESTTEAM00" ;;
esac
exit 0
CODESIGN
cat > "$T/stubs/security" <<SECURITY
#!/bin/sh
echo '  1) $IDENTITY "Developer ID Application: Test (TESTTEAM00)"'
echo '     1 valid identities found'
SECURITY
chmod +x "$T/stubs/cargo" "$T/stubs/codesign" "$T/stubs/security"

RUN="$T/repo/crates/p-ledge/mac/hand-test/identity-run.sh"
go() { HOME=$T/home TMPDIR=$T PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1; }
# with NAME=VALUE COMMAND...: COMMAND with that one variable set, in a subshell. A setting before a call of a function
# (`NAME=VALUE go ...`) stays set after the call in the sh of a Mac (bash 3.2 in POSIX mode), and so reaches every later
# case; in the sh of the guest it does not, so only a Mac shows the difference.
with() { ( export "$1"; shift; "$@" ); }
# The platform's question, answered "Linux": `uname` of a directory in front of the stand-ins, for the case that needs no Mac.
mkdir -p "$T/linux"
printf '#!/bin/sh\necho Linux\n' > "$T/linux/uname"
chmod +x "$T/linux/uname"

with PATH="$T/linux:$PATH" go --commit "$COMMIT" --identity "$IDENTITY"
check "this is no Mac: refused, nothing run" 'grep -q "this is no Mac" "$T/out" && ! grep -q "== step" "$T/out" && ! ls -d "$T"/identity-run.* > /dev/null 2>&1'
go --any-os --phase both
check "a part it does not have: refused" 'grep -q "\-\-phase is build, sign or check" "$T/out"'
go --any-os --commit "$COMMIT" --identity 123
check "a short identity: refused" 'grep -q "40 hex digits" "$T/out"'
go --any-os --commit "$COMMIT" --bogus
check "an argument it does not have: refused" 'grep -q "an argument this script does not have" "$T/out"'

go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "a run as the Mac would say: every step as expected, exit 0" 'test "$rc" -eq 0 && grep -q "every step as expected or to see" "$T/out"'
check "it leaves no state file and no directory" '! test -e "$T/home/procession-archives/hand-checks/identity.state" && ! ls -d "$T"/identity-run.* > /dev/null 2>&1'
check "the record is named last" 'tail -n 1 "$T/out" | grep -q "procession-archives/hand-checks/identity-.*\.log"'

with STUB_BAD=1 go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "a program that says another word than expected: the step differs, exit 1" \
  'test "$rc" -eq 1 && grep -q "differs: expected \"who reach=generally lower=- name=signed:TESTTEAM00" "$T/out" && grep -q "steps differed" "$T/out"'
check "and nothing is left of it" '! test -e "$T/home/procession-archives/hand-checks/identity.state" && ! ls -d "$T"/identity-run.* > /dev/null 2>&1'

# No value typed: the commit is the checkout's, the identity the keychain's one.
go --any-os; rc=$?
check "without an option: the checkout's commit and the keychain's identity, every step as expected" \
  'test "$rc" -eq 0 && grep -q "the checkout is on $COMMIT" "$T/out" && grep -q -- "--sign $IDENTITY " "$T/out"'

# In parts. codesign here writes down what it signed, to show which part signs.
cp "$T/stubs/codesign" "$T/stubs/codesign.plain"
cat > "$T/stubs/codesign" <<CODESIGN
#!/bin/sh
case "\$1" in --force) echo signed >> "$T/signatures" ;; esac
exec sh "$T/stubs/codesign.plain" "\$@"
CODESIGN
STATE=$T/home/procession-archives/hand-checks/identity.state
signatures() { cat "$T/signatures" 2> /dev/null | wc -l | tr -d ' '; }

go --any-os --phase sign
check "sign before build: refused" 'grep -q "\-\-phase build first" "$T/out"'
go --any-os --phase build; rc=$?
check "build: steps 1 and 2, nothing signed, the directory kept" \
  'test "$rc" -eq 0 && grep -q "== step 2" "$T/out" && ! grep -q "== step 3" "$T/out" && test "$(signatures)" = 0 && ls -d "$T"/identity-run.* > /dev/null && test -f "$STATE"'
go --any-os --phase check
check "check before sign: refused, and what was built stays" 'grep -q "has not ended well here" "$T/out" && ls -d "$T"/identity-run.* > /dev/null'
go --any-os --phase sign; rc=$?
check "sign: every signature, no check, the signed copies kept" \
  'test "$rc" -eq 0 && test "$(signatures)" = 5 && ! grep -q "== step 4" "$T/out" && ! grep -q "== step 2" "$T/out" && ls "$T"/identity-run.*/bin/dev > /dev/null'
rm "$T/signatures"
echo changed >> "$T/repo/tracked"
go --any-os --phase check
check "tracked files changed between the parts: refused, the signed copies stay" 'grep -q "tracked files" "$T/out" && ls "$T"/identity-run.*/bin/dev > /dev/null'
git -C "$T/repo" checkout -q -- .
go --any-os --phase check; rc=$?
check "check: steps 4 to 7 on the signed copies, no signature, nothing left" \
  'test "$rc" -eq 0 && grep -q "== step 7" "$T/out" && ! grep -q "== step 3" "$T/out" && test "$(signatures)" = 0 && ! test -e "$STATE" && ! ls -d "$T"/identity-run.* > /dev/null 2>&1'

# Two identities: one question, answered with a number.
OTHER=FEDCBA9876543210FEDCBA9876543210FEDCBA98
cp "$T/stubs/security" "$T/stubs/security.one"
cat > "$T/stubs/security" <<SECURITY
#!/bin/sh
echo '  1) $IDENTITY "Developer ID Application: Test (TESTTEAM00)"'
echo '  2) $OTHER "Developer ID Application: Other (TESTTEAM01)"'
SECURITY
echo 2 | go --any-os; rc=$?
check "two identities: asked once for a number, and the one chosen signs" \
  'grep -q "Type the number" "$T/out" && grep -q -- "--sign $OTHER " "$T/out" && ! grep -q -- "--sign $IDENTITY " "$T/out"'
go --any-os < /dev/null
check "two identities and no answer: refused, nothing run" 'grep -q "no Developer ID Application identity was found or chosen" "$T/out"'
mv "$T/stubs/security.one" "$T/stubs/security"

# A temporary directory reached through a link, as a Mac's is: undo still takes the kept directory away.
mkdir "$T/real-tmp" && ln -s "$T/real-tmp" "$T/linked-tmp"
HOME=$T/home TMPDIR=$T/linked-tmp/ PATH="$T/stubs:$PATH" sh "$RUN" --any-os --phase build > "$T/out" 2>&1
HOME=$T/home TMPDIR=$T/linked-tmp/ PATH="$T/stubs:$PATH" sh "$RUN" --any-os --undo > "$T/out" 2>&1; rc=$?
check "undo removes a kept directory under a linked temporary directory" 'test "$rc" -eq 0 && ! test -e "$STATE" && ! ls -d "$T"/real-tmp/identity-run.* > /dev/null 2>&1'

# Another commit than the checkout's.
echo two > "$T/repo/crates/p-ledge/mac/hand-test/x"
(cd "$T/repo" && git add -A && git commit -q -m two)
go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "a checkout that is not on the commit named: stopped before any build, exit 1" \
  'test "$rc" -eq 1 && grep -q "this checkout is on" "$T/out" && ! grep -q "step 2" "$T/out"'

# An earlier run left a state file: refused until undone; undo takes the directory away and a process under it.
# The process under its directory is a script of the test's own, never a copy of a system binary: a Mac kills a copy of
# one of its own programs at its start, and then nothing is left to end. It waits for a file that never comes, and the
# hang guard ends it with status 1, not the 143 of an end by TERM.
mkdir -p "$T/identity-run.OLD"
cat > "$T/identity-run.OLD/sleeper" <<'SLEEPER'
#!/bin/sh
. "$STANDIN_HELPERS"
hang_wait '[ -e "$0.never" ]'
SLEEPER
chmod +x "$T/identity-run.OLD/sleeper"
"$T/identity-run.OLD/sleeper" &
SLEEPER=$!
hang_wait 'pgrep -f "$T/identity-run.OLD/"'
printf 'R=%s\n' "$T/identity-run.OLD" > "$T/home/procession-archives/hand-checks/identity.state"
go --any-os --commit HEAD --identity "$IDENTITY"
check "an earlier run left something: refused, and it names the undo" 'grep -q "identity-run.sh --undo" "$T/out"'
go --any-os --undo
# A child that was ended is reaped by wait with the status of the signal (143: SIGTERM).
wait "$SLEEPER"; ended=$?
check "undo ends the process under the directory and removes it" \
  '! test -e "$T/identity-run.OLD" && test "$ended" -eq 143 && ! test -e "$T/home/procession-archives/hand-checks/identity.state"'
printf 'R=%s\n' "/etc" > "$T/home/procession-archives/hand-checks/identity.state"
go --any-os --undo
check "undo does not remove a directory it did not make" 'test -d /etc && grep -q "did not make" "$T/out"'

if [ "$FAILS" -eq 0 ]; then echo "all checks passed"; exit 0; fi
echo "$FAILS checks failed"
exit 1
