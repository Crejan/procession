#!/bin/sh
# The flow of package-run.sh, against stand-ins for the installer, the package, launchd, codesign and the installed
# pledge and app. It runs on any system. The copy of the script it runs has the system's paths under the test's own
# directory. It shows nothing of macOS, of the package or of pledge, and nothing of whom pledge admits: that is what the
# script is for. It shows which steps each part runs and which of them use sudo, that the parts need no value, what is kept
# between them, that only a package the script installed is taken away, what part app reads to call a step as expected, and
# that no end of it leaves the copy of the app's program or a process of it.
#   sh crates/p-ledge/mac/hand-test/tests/package-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../../../../.." && pwd -P) || exit 2
. "$ROOT/ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
T=$(mktemp -d "${TMPDIR:-/tmp}/package-run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
trap 'rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; tail -n 30 "$T/out" 2> /dev/null | sed 's/^/    | /'; fi; }

SYS=$T/sys
F=$T/fake
TREE=$T/repo/crates/p-ledge
mkdir -p "$TREE/mac/hand-test" "$TREE/doc" "$T/home/Downloads" "$T/stubs" "$F" "$SYS/usr/local" "$SYS/Library/LaunchAgents" "$SYS/Applications"
moved() {
  sed -e "s#/usr/local#$SYS/usr/local#g" -e "s#/Library/LaunchAgents#$SYS/Library/LaunchAgents#g" \
    -e "s#/Applications#$SYS/Applications#g" \
    -e "s#/tmp/pledge-package\\.#$T/pledge-package.#g" "$1" > "$2"
}
moved "$HERE/../package-run.sh" "$TREE/mac/hand-test/package-run.sh"
moved "$HERE/../../../doc/package-on-a-mac.md" "$TREE/doc/package-on-a-mac.md"
cp "$HERE/../found.sh" "$TREE/mac/hand-test/found.sh"
. "$HERE/../found.sh"
export STANDIN_HELPERS=$HERE/../found.sh
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one && git tag release-9.9
) || exit 2
COMMIT12=$(git -C "$T/repo" rev-parse --short=12 HEAD)

HOLDER=de.c-it-work.procession.pledge.holder
profile() {
  printf '<plist><dict><key>Entitlements</key><dict>\n\t<key>com.apple.application-identifier</key>\n\t<string>%s</string>\n</dict></dict></plist>\n' "$1" > "$2"
}
profile "TESTTEAM00.$HOLDER" "$T/home/Downloads/release holder.provisionprofile"
profile "TESTTEAM00.de.example.hand.holder" "$T/home/Downloads/hand-checks.provisionprofile"
PKG=$T/home/procession-archives/release-9.9/mac/release/procession-release-9.9-arm64.pkg
mkdir -p "$(dirname "$PKG")" && echo package > "$PKG"

stub() { cat > "$T/stubs/$1"; chmod +x "$T/stubs/$1"; }
# The test's clock. A stand-in that leaves undone what the script waits for writes into $F/instant how many of the
# script's seconds pass at once: the script's patience runs out for what will not come, and for nothing else. The
# stand-ins themselves sleep with /bin/sleep.
stub sleep <<S
#!/bin/sh
left=\$(cat "$F/instant" 2> /dev/null)
[ "\${left:-0}" -gt 0 ] || exec /bin/sleep "\$@"
echo "\$((left - 1))" > "$F/instant"
S
stub uname <<'S'
#!/bin/sh
echo Darwin
S
stub sw_vers <<'S'
#!/bin/sh
echo 0.0
S
stub security <<'S'
#!/bin/sh
case "$1" in
  find-identity) echo '  1) 0123456789ABCDEF0123456789ABCDEF01234567 "Developer ID Application: Test (TESTTEAM00)"' ;;
  cms) cat "$4" ;;
esac
S
stub pkgutil <<'S'
#!/bin/sh
case "$1" in
  --check-signature) echo "Status: signed by a developer certificate issued by Apple for distribution"
    echo "Signed with a trusted timestamp on: now"; echo "1. Developer ID Installer: Test (TESTTEAM00)" ;;
  --pkg-info) echo "No receipt for '$2' found at '/'."; exit 1 ;;
esac
S
stub spctl <<'S'
#!/bin/sh
echo "package: accepted"
echo "source=Notarized Developer ID"
S
stub codesign <<S
#!/bin/sh
case "\$1 \$2" in
  "--verify "*) shift 3; for f in "\$@"; do echo "\$f: valid on disk"; echo "\$f: satisfies its Designated Requirement"; done ;;
  "--display --entitlements")
    # The app carries none, unless a case says otherwise.
    case "\$4" in
      */pledge.app) if [ -e "$F/app-entitled" ]; then echo "[Key] com.apple.security.get-task-allow"; fi ;;
      */preserve.app) if [ -e "$F/preserve-app-entitled" ]; then echo "[Key] com.apple.security.get-task-allow"; fi ;;
      *) printf '%s\n' com.apple.application-identifier keychain-access-groups com.apple.developer.team-identifier TESTTEAM00.$HOLDER ;;
    esac ;;
  "--force --sign") ;;
  "--display "*)
    case "\$3" in */copy/pledge-app|*/copy/preserve-app) if [ -e "$F/copy-keeps-signature" ]; then echo "Signature size=9000"; else echo "Signature=adhoc"; fi
      n=\${3##*/}; echo "Identifier=de.c-it-work.procession.\${n%-app}.app"; exit 0 ;; esac
    case "\$3" in *holder.app) id=$HOLDER ;; */pledge.app) id=de.c-it-work.procession.pledge.app ;; */preserve.app) id=de.c-it-work.procession.preserve.app ;; *dialog) id=de.c-it-work.procession.dialog ;; *) id=de.c-it-work.procession.pledge ;; esac
    printf '%s\n' "Identifier=\$id" "TeamIdentifier=TESTTEAM00" "CodeDirectory flags=0x10000(runtime)" "Authority=Developer ID Application: Test" "Timestamp=now" ;;
esac
S
stub sudo <<S
#!/bin/sh
echo "\$*" >> "$F/sudo.log"
if [ "\$1" = grep ]; then
  for role in holder.asking holder.automatic serve; do echo "pledge package: loaded de.c-it-work.procession.pledge.\$role for the user"; done
  echo "pledge package: loaded de.c-it-work.procession.preserve.serve for the user"
else exec "\$@"; fi
S
# The installed pledge.
cat > "$T/pledge" <<S
#!/bin/sh
case "\$1" in
  --version) echo "pledge 0.1.0 (release release-9.9, built from $COMMIT12)" ;;
  status) echo "keys:" ;;
  programs) [ "\$2" != list ] || echo "blocked  /usr/bin/example-one" ;;
  history)
    echo "2026-01-01T00:00:00Z #2 event program-blocked program=/usr/bin/example-one"
    [ ! -e "$F/forgot" ] || echo "2026-01-01T00:00:09Z #3 event program-forgotten program=/usr/bin/example-one" ;;
  serve)
    shift
    while [ "\$#" -gt 0 ]; do [ "\$1" != --state-dir ] || state=\$2; shift; done
    c=\$state/config.json
    if [ -f "\$c" ]; then
      grep -q '"key_holder":' "\$c" && echo "key_holder in config.json: it names a key holder program; config.json cannot turn them off or name others"
      grep -q '"key_holder_service":' "\$c" && echo "key_holder_service in config.json: it names another key holder than the one built in"
      grep -q '"dialog":' "\$c" && echo "dialog in config.json: it names another dialog program than the one built in"
      exit 1
    fi
    [ -e "$F/loaded.$HOLDER.asking" ] || { echo "the key holder service is not there: it comes with the package"; exit 1; }
    echo "pledge: use these directories with every command:"
    echo "pledge: the keys are held by the key holder built into this release, and a presence check is its prompt."
    echo "pledge: serving. SSH agent socket: \$state/agent.sock"
    echo "pledge: control socket: only programs signed by team TESTTEAM00 may use it, by their own code signature"
    # What the stand-in for the app puts in $F/dropped, this one says, as pledge says it of a connection it drops.
    . "\$STANDIN_HELPERS"
    say_drops() { if [ -e "$F/dropped" ]; then cat "$F/dropped"; rm -f "$F/dropped"; fi; }
    stand_while 'say_drops; [ -d "$F" ]' ;;
esac
S
chmod +x "$T/pledge"
# The installed app's program, and so the copy of it. Installed: a person presses Forget in it, unless a case says that
# nobody does or that pledge drops it. The copy: pledge drops it, unless a case says it lets it in. Each does its part
# first, to the line the serving pledge says of it, then says that it has ($F/acted) and runs on until the script ends it.
cat > "$T/app-parts" <<S
drop() { echo "pledge: control socket: a connection was dropped: it is not code that holds a Developer ID signature, valid and with the hardened runtime" > "$F/dropped.new" && mv "$F/dropped.new" "$F/dropped"; }
# said: waits until the stand-in for pledge has said the drop.
. "\$STANDIN_HELPERS"
said() { hang_wait '[ ! -e "$F/dropped" ]'; }
# never: what the script waits for will not come: its patience may pass at once.
never() { echo $HANG_GUARD > "$F/instant"; }
runs_on() { : > "$F/acted"; stand_while '[ -d "$F" ]'; }
S
cat > "$T/pledge-app" <<S
#!/bin/sh
. "$T/app-parts"
case "\$0" in
  */copy/pledge-app)
    if [ -e "$F/interrupt" ]; then kill -TERM \$PPID; elif [ -e "$F/copy-let-in" ]; then never; else drop; fi ;;
  *)
    if [ -e "$F/app-dropped" ]; then drop; said; never
    elif [ -e "$F/nobody-presses" ]; then never
    else : > "$F/forgot"; fi ;;
esac
runs_on
S
chmod +x "$T/pledge-app"
# preserve's app and the copy of it ask pledge on the Setup pane: the installed one is answered, the copy is dropped, unless a
# case says otherwise.
cat > "$T/preserve-app" <<S
#!/bin/sh
. "$T/app-parts"
case "\$0" in
  */copy/preserve-app)
    if [ -e "$F/interrupt" ]; then kill -TERM \$PPID; elif [ -e "$F/copy-let-in" ]; then never; else drop; fi ;;
  *) if [ -e "$F/app-dropped" ]; then drop; said; fi ;;
esac
runs_on
S
chmod +x "$T/preserve-app"
stub open <<S
#!/bin/sh
# open -n APP [--args ...]: the app runs on, detached.
app=\$2
shift 2
[ "\$#" = 0 ] || shift
rm -f "$F/forgot" "$F/acted"
n=\${app##*/}
"\$app/Contents/MacOS/\${n%.app}-app" "\$@" < /dev/null > /dev/null 2>&1 &
# Not before the app has done its part: what the person sees and says of it comes after it. An app that pledge drops
# never does its part, and its case says so with app-dropped: there is nothing to wait for.
. "\$STANDIN_HELPERS"
hang_wait '[ -e "$F/acted" ] || [ -e "$F/app-dropped" ]'
S
# The installer puts the package's files there and loads its four services; preserve serve makes its socket.
stub installer <<S
#!/bin/sh
lib=$SYS/usr/local/libexec/pledge
mkdir -p "\$lib/pledge-key-holder.app/Contents/MacOS" "$SYS/usr/local/bin"
cp "$T/home/Downloads/release holder.provisionprofile" "\$lib/pledge-key-holder.app/Contents/embedded.provisionprofile"
: > "\$lib/pledge-dialog"
cp "$T/pledge" "$SYS/usr/local/bin/pledge"
: > "$SYS/usr/local/bin/pact"
: > "$SYS/usr/local/bin/preserve"
mkdir -p "$SYS/Applications/pledge.app/Contents/MacOS"
: > "$SYS/Applications/pledge.app/Contents/Info.plist"
cp "$T/pledge-app" "$SYS/Applications/pledge.app/Contents/MacOS/pledge-app"
mkdir -p "$SYS/Applications/preserve.app/Contents/MacOS"
: > "$SYS/Applications/preserve.app/Contents/Info.plist"
cp "$T/preserve-app" "$SYS/Applications/preserve.app/Contents/MacOS/preserve-app"
mkdir -p "$T/home/Library/Application Support/p-reserve"
: > "$T/home/Library/Application Support/p-reserve/p-reserve.sock"
for id in $HOLDER.asking $HOLDER.automatic de.c-it-work.procession.pledge.serve de.c-it-work.procession.preserve.serve; do
  : > "$SYS/Library/LaunchAgents/\$id.plist"; : > "$F/loaded.\$id"
done
echo 100 > "$F/pid"
cat > "\$lib/uninstall.sh" <<U
rm -rf "$SYS/Applications/pledge.app" "$SYS/Applications/preserve.app" "$SYS/usr/local/libexec/pledge" "$SYS/usr/local/bin/pledge" "$SYS/usr/local/bin/pact" "$SYS/usr/local/bin/preserve"
rm -f "$SYS"/Library/LaunchAgents/*.plist "$F"/loaded.*
echo "pledge package: removed."
U
echo "installer: The install was successful."
S
stub launchctl <<S
#!/bin/sh
case "\$1" in
  print)
    id=\${2##*/}
    [ -e "$F/loaded.\$id" ] || { echo "Could not find service \\"\$id\\" in domain"; exit 113; }
    case "\$id" in
      *.preserve.serve) printf '\tstate = running\n\tprogram = $SYS/usr/local/bin/preserve\n\targuments = {\n\t\tserve\n\t}\n' ;;
      *.serve) printf '\tstate = running\n\tpid = %s\n\tprogram = $SYS/usr/local/bin/pledge\n\targuments = {\n\t\tserve\n\t}\n' "\$(cat "$F/pid")" ;;
      *) printf '\tstate = not running\n\tprogram = $SYS/usr/local/libexec/pledge/pledge-key-holder.app/Contents/MacOS/pledge-key-holder\n' ;;
    esac ;;
  kill) echo \$((\$(cat "$F/pid") + 1)) > "$F/pid" ;;
  bootout) rm -f "$F/loaded.\${2##*/}" ;;
  bootstrap) id=\${3##*/}; : > "$F/loaded.\${id%.plist}" ;;
esac
S
# The app's processes are looked for among the real ones, by paths under this test's own directory.
stub pgrep <<S
#!/bin/sh
case "\$2" in
  *"$T"*) exec $(command -v pgrep) "\$@" ;;
esac
case "\$2" in
  pledge-key-holder) echo "1 pledge-key-holder asking"; echo "2 pledge-key-holder automatic" ;;
  *) exit 1 ;;
esac
S
stub lsof <<'S'
#!/bin/sh
d=${TMPDIR%/}
for s in agent control service; do echo "pledge 100 u unix $d/pledge/$s.sock"; done
S
stub ls <<'S'
#!/bin/sh
[ "$1" = -ld ] || exec /bin/ls "$@"
shift
for f in "$@"; do echo "drwxr-xr-x  1 root  wheel  0 Jan  1 00:00 $f"; done
S

RUN=$TREE/mac/hand-test/package-run.sh
STATE=$T/home/procession-archives/hand-checks/package.state
echo > "$T/return"
# For preserve's app: the return, what the person says of the Setup pane, then of the window. A whole run reads it too.
printf '\ny\ny\n' > "$T/sees"
printf '\npledge is not running.\n' > "$T/sees-other"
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
# go ARGUMENTS...: one run, under limits of the kernel; the person's return is on its input, unless $IN says otherwise.
go() {
  rm -f "$F/sudo.log" "$F/forgot" "$F/dropped" "$F/instant"
  ( ulimit -t 60; ulimit -f 20000
    HOME=$T/home TMPDIR=$T PATH="$T/stubs:$PATH" sh "$RUN" "$@" ) > "$T/out" 2>&1 < "${IN:-$T/return}"
}
# no_app_left: no process of the installed app or of the copy, and no copy.
no_app_left() { ! pgrep -f "(pledge-app --socket-dir|preserve-app --pledge-socket-dir) $T/pledge-package|$SYS/Applications/preserve.app/Contents/MacOS/preserve-app\$" > /dev/null 2>&1 && ! ls -d "$T"/pledge-package.*/copy > /dev/null 2>&1; }
verdict() { grep -q "^  | $1" "$T/out"; }
installed() { test -e "$SYS/usr/local/libexec/pledge/uninstall.sh"; }
sudos() { cat "$F/sudo.log" 2> /dev/null | wc -l | tr -d ' '; }
steps() { sed -n 's/^== step //p' "$T/out" | tr '\n' ' '; }
nothing_left() { ! installed && ! test -e "$STATE" && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1; }
ALL="1 2 3 4 5 6 7 8 9 10 11 12 39 40 44 45 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 41 42 43 46 47 48 31 32 33 34 35 36 37 "

printf '\n\ny\ny\n' > "$T/whole"
IN=$T/whole; go; rc=$?; IN=''
check "a whole run without a value: tag, package, team and profile are found, every step as expected" \
  'test "$rc" -eq 0 && test "$(steps)" = "$ALL" && grep -q "release holder.provisionprofile" "$T/out"'
check "it leaves nothing, so that the next run starts" 'nothing_left && no_app_left'

# The build scripts' value comes before the kept path, and both before the file in Downloads.
ARCHIVES=$T/home/procession-archives
mkdir -p "$ARCHIVES/profiles"
cp "$T/home/Downloads/release holder.provisionprofile" "$ARCHIVES/profiles/pledge-holder-release.provisionprofile"
cp "$T/home/Downloads/release holder.provisionprofile" "$T/home/named.provisionprofile"
took() { grep -qxF "HOLDER_PROFILE='$1'" "$STATE"; }
printf 'holder_profile=%s\n' "$T/home/named.provisionprofile" > "$ARCHIVES/mac-release.values"
go --phase install; rc=$?
check "the profile is the one the build scripts' values name" 'test "$rc" -eq 0 && took "$T/home/named.provisionprofile"'
go --undo
rm "$ARCHIVES/mac-release.values"
go --phase install; rc=$?
check "without that, the one at the kept path" 'test "$rc" -eq 0 && took "$ARCHIVES/profiles/pledge-holder-release.provisionprofile"'
go --undo
rm -r "${ARCHIVES:?}/profiles"

go --phase checks
check "checks before install: refused" 'grep -q "\-\-phase install first" "$T/out"'
go --phase both
check "a part it does not have: refused" 'grep -q "\-\-phase is install, checks, app, preserve-app or remove" "$T/out"'

go --phase install; rc=$?
check "install: steps 1 to 5 with sudo, and the package stays" \
  'test "$rc" -eq 0 && test "$(steps)" = "1 2 3 4 5 " && test "$(sudos)" = 2 && installed && test -f "$STATE"'
go --phase install
check "install again: refused, the package stays" 'grep -q "an earlier run left something" "$T/out" && installed'
go --phase checks; rc=$?
check "checks: steps 6 to 30, 37 to 40, 44 and 45, no sudo, the package stays with its services loaded" \
  'test "$rc" -eq 0 && test "$(steps)" = "6 7 8 9 10 11 12 39 40 44 45 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 37 " && test "$(sudos)" = 0 && installed && test -e "$F/loaded.$HOLDER.asking" && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1'
go --phase app; rc=$?
check "app: steps 41 to 43 and 37, no sudo, the package stays, no app and no copy left" \
  'test "$rc" -eq 0 && test "$(steps)" = "41 42 43 37 " && test "$(sudos)" = 0 && installed && no_app_left && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1'
check "its record has a line for each of the three steps" 'verdict "41: as expected" && verdict "42: as expected" && verdict "43: as expected"'
: > "$F/nobody-presses"
go --phase app; rc=$?
check "app: a record without the app's command differs at 42, and 43 still runs" \
  'test "$rc" -eq 1 && verdict "42: differs: " && verdict "43: as expected" && installed && no_app_left'
rm "$F/nobody-presses"
: > "$F/app-dropped"
go --phase app; rc=$?
check "app: pledge dropping the installed app differs, with pledge's line" \
  'test "$rc" -eq 1 && grep -q "42: differs: pledge dropped a connection: pledge: control socket" "$T/out" && no_app_left'
rm "$F/app-dropped"
: > "$F/copy-let-in"
go --phase app; rc=$?
check "app: a copy that pledge does not drop differs at 43, and the copy is removed" \
  'test "$rc" -eq 1 && verdict "42: as expected" && verdict "43: differs: " && installed && no_app_left'
rm "$F/copy-let-in"
: > "$F/copy-keeps-signature"
go --phase app; rc=$?
check "app: a copy that is not signed ad hoc is not run" \
  'test "$rc" -eq 1 && verdict "43: differs: expected \"Signature=adhoc\"" && ! grep -q "copy/pledge-app --socket-dir .* &" "$T/out" && no_app_left'
rm "$F/copy-keeps-signature"
IN=/dev/null; go --phase app; rc=$?; IN=''
check "app: with nobody at the terminal the app is not opened" 'test "$rc" -eq 1 && ! grep -q "^+ open " "$T/out" && no_app_left'
IN=$T/sees; go --phase preserve-app; rc=$?; IN=''
check "preserve-app: steps 46, 47, 48 and 37, no sudo, the package stays, no app and no copy left" \
  'test "$rc" -eq 0 && test "$(steps)" = "46 47 48 37 " && verdict "46: as expected" && verdict "47: as expected" && verdict "48: as expected" && test "$(sudos)" = 0 && installed && no_app_left && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1'
IN=$T/sees-other; go --phase preserve-app; rc=$?; IN=''
check "preserve-app: a Setup pane that does not show pledge's answers differs at 46, and 47 still runs; no answer on the window differs at 48" \
  'test "$rc" -eq 1 && verdict "46: differs: the Setup pane does not show" && verdict "47: as expected" && verdict "48: differs: " && no_app_left'
: > "$F/app-dropped"
IN=$T/sees; go --phase preserve-app; rc=$?; IN=''
check "preserve-app: pledge dropping the installed app differs, whatever the person says" \
  'test "$rc" -eq 1 && grep -q "46: differs: pledge dropped a connection: pledge: control socket" "$T/out" && no_app_left'
rm "$F/app-dropped"
: > "$F/copy-let-in"
IN=$T/sees; go --phase preserve-app; rc=$?; IN=''
check "preserve-app: a copy that pledge does not drop differs at 47, and the copy is removed" \
  'test "$rc" -eq 1 && verdict "46: as expected" && verdict "47: differs: " && installed && no_app_left'
rm "$F/copy-let-in"
go --phase remove; rc=$?
check "remove: steps 31 to 36, and nothing is left" 'test "$rc" -eq 0 && test "$(steps)" = "31 32 33 34 35 36 " && test "$(sudos)" = 1 && nothing_left'

go --phase install
: > "$F/app-entitled"
go --phase checks; rc=$?
check "an installed app that carries an entitlement differs" 'test "$rc" -eq 1 && grep -q "40: differs: " "$T/out"'
rm "$F/app-entitled"
: > "$F/preserve-app-entitled"
go --phase checks; rc=$?
check "preserve's installed app with an entitlement differs" \
  'test "$rc" -eq 1 && grep -q "45: differs: " "$T/out" && ! grep -q "40: differs: " "$T/out"'
rm "$F/preserve-app-entitled"
go --undo

go --phase install
go --undo; rc=$?
check "undo between the parts takes the package away" 'test "$rc" -eq 0 && nothing_left'

go --phase install
: > "$F/interrupt"
go --phase app; rc=$?
check "app: interrupted while the copy runs, the copy and its process go, and the package with them" \
  'test "$rc" -eq 1 && grep -q "STOP: interrupted in step 43" "$T/out" && no_app_left && nothing_left'
rm "$F/interrupt"

# A package that was there before the run is not this script's to take away.
HOME=$T/home PATH="$T/stubs:$PATH" sh "$T/stubs/installer" > /dev/null
go; rc=$?
check "a package already there: stopped at step 3, and it is still there" \
  'test "$rc" -eq 1 && grep -q "STOP: something of an earlier installation" "$T/out" && test "$(sudos)" = 0 && installed'
go --undo; rc=$?
check "undo does not take it away either, and says so" 'test "$rc" -eq 1 && grep -q "takes away only what it installed" "$T/out" && installed'
sh "$SYS/usr/local/libexec/pledge/uninstall.sh" > /dev/null
rm -f "$STATE"

echo changed >> "$TREE/mac/hand-test/found.sh.note"
git -C "$T/repo" add -A && git -C "$T/repo" commit -q -m two
go --phase install
check "no release tag on the checkout's commit: refused, nothing installed" 'grep -q "no tag release-\* is on this commit" "$T/out" && ! installed'

if [ "$FAILS" -eq 0 ]; then echo "all checks passed"; exit 0; fi
echo "$FAILS checks failed"
exit 1
