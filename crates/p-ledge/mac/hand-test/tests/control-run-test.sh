#!/bin/sh
# The flow of control-run.sh, against stand-ins for cargo, codesign, security, pledge and the example client. It runs on any
# system with python3. It shows nothing of Security.framework, libproc or macOS: what those say is what the script is for. It
# shows that the script compares what pledge and the client print with the words it expects, says where they differ, stops
# where it must, refuses what it must refuse, ends pledge and takes away what it made.
#   sh crates/p-ledge/mac/hand-test/tests/control-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
SCRIPT=$HERE/../control-run.sh
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/control-run-test.XXXXXX") || exit 2
trap 'rm -rf "$T"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 30 "$T/out" 2> /dev/null | sed 's/^/    | /'; fi; }

mkdir -p "$T/repo/crates/p-ledge/mac/hand-test" "$T/home" "$T/stubs" "$T/base"
cp "$SCRIPT" "$HERE/../found.sh" "$T/repo/crates/p-ledge/mac/hand-test/"
. "$HERE/../found.sh" || exit 2
export HANG_GUARD
export STANDIN_HELPERS=$HERE/../found.sh
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one
) || exit 2
COMMIT=$(git -C "$T/repo" rev-parse HEAD)
IDENTITY=0123456789ABCDEF0123456789ABCDEF01234567

# pledge: says what a release's pledge says and takes a connection at the socket. STUB_OPEN=1: it did not read its own team.
cat > "$T/stubs/pledge" <<'PLEDGE'
#!/bin/sh
[ "$1" = serve ] || exit 2
shift
while [ "$#" -gt 0 ]; do case "$1" in --socket-dir) dir=$2 ;; esac; shift; done
python3 -c 'import signal,socket,sys; s=socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(1); signal.pause()' "$dir/control.sock" &
py=$!
. "$STANDIN_HELPERS"
hang_wait '[ -S "$dir/control.sock" ]' 
trap 'kill $py 2> /dev/null; exit 0' TERM
echo "pledge: serving. SSH agent socket: $dir/agent.sock" >&2
if [ "${STUB_OPEN:-0}" = 1 ]; then
  echo "pledge: control socket: every program of this user may use it (this is no release's pledge)" >&2
else
  echo "pledge: control socket: only programs signed by team TESTTEAM00 may use it, by their own code signature" >&2
fi
wait
PLEDGE
# control-peer: answers as pledge would for the program it was copied as. STUB_WIDE=1: preserve's app is let in too far.
cat > "$T/stubs/peer" <<'PEER'
#!/bin/sh
v=$(basename "$0")
sock=$2 name=$3
log=$(dirname "$sock")/../serve.log
all='["status","services.list","setup","record","events.subscribe","jobs.list","jobs.cancel"]'
[ "$1" != via-nc ] || { echo "pledge: control socket: a connection was dropped: stub ($v via nc)" >> "$log"; echo dropped; exit 0; }
case "$v:$name" in
  cli:status|app:status) echo '{"data":{"keys":0,"protocol":{"commands":'"$all"',"events":true}},"result":"ok"}' ;;
  cli:record) echo '{"data":{"entries":[{"seq":1}],"next":null},"result":"ok"}' ;;
  app:jobs.list) echo '{"data":{"jobs":[]},"result":"ok"}' ;;
  cli:events.subscribe) echo '{"data":{"seq":1},"result":"ok"}' ;;
  cli:keys.create) echo '{"error":"bad-arguments","result":"error"}' ;;
  cli:keys.list) echo '{"data":{"keys":[]},"result":"ok"}' ;;
  cli:backup.target|pres:backup.target) echo '{"error":"no-backup","result":"error"}' ;;
  engine:backup.target) if [ "${STUB_ENGINE_TARGET:-0}" = 1 ]; then echo '{"error":"no-backup","result":"error"}'; else echo '{"error":"refused","result":"error"}'; fi ;;
  engine:*) echo '{"error":"refused","result":"error"}' ;;
  pres:status) echo '{"data":{"version":"0","protocol":{"commands":["status","keys.list","backup.target"],"events":false}},"result":"ok"}' ;;
  pres:keys.list) echo '{"data":{"keys":[]},"result":"ok"}' ;;
  pres:*) if [ "${STUB_WIDE:-0}" = 1 ] && [ "$name" = record ]; then echo '{"data":{"entries":[]},"result":"ok"}'; else echo '{"error":"refused","result":"error"}'; fi ;;
  *) echo "pledge: control socket: a connection was dropped: stub ($v)" >> "$log"; echo dropped ;;
esac
PEER
cat > "$T/stubs/cargo" <<'CARGO'
#!/bin/sh
dir=''
while [ "$#" -gt 0 ]; do [ "$1" = --target-dir ] && dir=$2; shift; done
mkdir -p "$dir/debug/examples" && cp "$(dirname "$0")/pledge" "$dir/debug/pledge" && cp "$(dirname "$0")/peer" "$dir/debug/examples/control-peer"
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
chmod +x "$T/stubs/pledge" "$T/stubs/peer" "$T/stubs/cargo" "$T/stubs/codesign" "$T/stubs/security"

RUN="$T/repo/crates/p-ledge/mac/hand-test/control-run.sh"
# with NAME=VALUE COMMAND...: COMMAND with that one variable set, in a subshell. A setting before a call of a function
# (`NAME=VALUE go ...`) stays set after the call in the sh of a Mac (bash 3.2 in POSIX mode), and so reaches every later
# case; in the sh of the guest it does not, so only a Mac shows the difference.
with() { ( export "$1"; shift; "$@" ); }
# The platform's question, answered "Linux": `uname` of a directory in front of the stand-ins, for the case that needs no Mac.
mkdir -p "$T/linux"
printf '#!/bin/sh\necho Linux\n' > "$T/linux/uname"
chmod +x "$T/linux/uname"
go() { HOME=$T/home TMPDIR=$T CONTROL_RUN_BASE=$T/base PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1; }
left() { ls -d "$T"/base/control-run.* > /dev/null 2>&1 || pgrep -f "$T/base/control-run" > /dev/null 2>&1; }

with PATH="$T/linux:$PATH" go --commit "$COMMIT" --identity "$IDENTITY"
check "this is no Mac: refused, nothing run" 'grep -q "this is no Mac" "$T/out" && ! grep -q "== step" "$T/out" && ! left'
go --any-os --phase both
check "a part it does not have: refused" 'grep -q "\-\-phase is build, sign or check" "$T/out"'
go --any-os --commit "$COMMIT" --identity 123
check "a short identity: refused" 'grep -q "40 hex digits" "$T/out"'

go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "a run as a release's pledge would answer: every step as expected, exit 0" 'test "$rc" -eq 0 && grep -q "every step as expected or to see" "$T/out"'
check "it ends pledge and leaves no state file, no directory, no process" '! test -e "$T/home/procession-archives/hand-checks/control.state" && ! left'
check "the record is named last" 'tail -n 1 "$T/out" | grep -q "procession-archives/hand-checks/control-.*\.log"'

with STUB_OPEN=1 go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "a pledge that did not read its own team: step 4 differs, nothing is asked of it, exit 1" \
  'test "$rc" -eq 1 && grep -q "did not read its own team" "$T/out" && ! grep -q "step 5" "$T/out"'
check "and nothing is left of it" '! test -e "$T/home/procession-archives/hand-checks/control.state" && ! left'

with STUB_WIDE=1 go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "preserve's app let in further than it may be: the step differs, exit 1" \
  'test "$rc" -eq 1 && grep -q "differs: expected \"\\\"error\\\":\\\"refused\\\"\"" "$T/out"'
check "and nothing is left of it" '! test -e "$T/home/procession-archives/hand-checks/control.state" && ! left'

with STUB_ENGINE_TARGET=1 go --any-os --commit "$COMMIT" --identity "$IDENTITY"; rc=$?
check "preserve's engine still answered backup.target: the step differs, exit 1" \
  'test "$rc" -eq 1 && grep -q "differs: expected \"\\\"error\\\":\\\"refused\\\"\"" "$T/out"'
check "and nothing is left of it" '! test -e "$T/home/procession-archives/hand-checks/control.state" && ! left'

# In parts, with no value typed. codesign writes down what it signed, to show which part signs.
cp "$T/stubs/codesign" "$T/stubs/codesign.plain"
cat > "$T/stubs/codesign" <<CODESIGN
#!/bin/sh
case "\$1" in --force) echo signed >> "$T/signatures" ;; esac
exec sh "$T/stubs/codesign.plain" "\$@"
CODESIGN
signatures() { cat "$T/signatures" 2> /dev/null | wc -l | tr -d ' '; }
go --any-os --phase build; rc=$?
check "build: nothing signed, no pledge started, the directory kept" \
  'test "$rc" -eq 0 && test "$(signatures)" = 0 && ! grep -q "== step 3" "$T/out" && left'
go --any-os --phase sign; rc=$?
check "sign: every signature with the keychain's one identity, nothing served" \
  'test "$rc" -eq 0 && test "$(signatures)" = 8 && grep -q -- "--sign $IDENTITY " "$T/out" && ! grep -q "== step 4" "$T/out"'
rm "$T/signatures"
go --any-os --phase check; rc=$?
check "check: serves and asks the signed copies, signs nothing, leaves nothing" \
  'test "$rc" -eq 0 && grep -q "== step 8" "$T/out" && test "$(signatures)" = 0 && ! test -e "$T/home/procession-archives/hand-checks/control.state" && ! left'

# An earlier run left a state file: refused until undone; undo ends the process under the directory and removes it.
# The process under its directory is a script of the test's own, never a copy of a system binary: a Mac kills a copy of
# one of its own programs at its start, and then nothing is left to end. It waits for a file that never comes, and the
# hang guard ends it with status 1, not the 143 of an end by TERM.
mkdir -p "$T/base/control-run.OLD"
cat > "$T/base/control-run.OLD/sleeper" <<'SLEEPER'
#!/bin/sh
. "$STANDIN_HELPERS"
hang_wait '[ -e "$0.never" ]'
SLEEPER
chmod +x "$T/base/control-run.OLD/sleeper"
"$T/base/control-run.OLD/sleeper" &
SLEEPER=$!
hang_wait 'pgrep -f "$T/base/control-run.OLD/"'
printf 'R=%s\n' "$T/base/control-run.OLD" > "$T/home/procession-archives/hand-checks/control.state"
go --any-os --commit HEAD --identity "$IDENTITY"
check "an earlier run left something: refused, and it names the undo" 'grep -q "control-run.sh --undo" "$T/out"'
go --any-os --undo
wait "$SLEEPER"; ended=$?
check "undo ends the process under the directory and removes it" \
  '! test -e "$T/base/control-run.OLD" && test "$ended" -eq 143 && ! test -e "$T/home/procession-archives/hand-checks/control.state"'
printf 'R=%s\n' "/etc" > "$T/home/procession-archives/hand-checks/control.state"
go --any-os --undo
check "undo does not remove a directory it did not make" 'test -d /etc && grep -q "did not make" "$T/out"'

if [ "$FAILS" -eq 0 ]; then echo "all checks passed"; exit 0; fi
echo "$FAILS checks failed"
exit 1
