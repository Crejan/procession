#!/bin/sh
# The flow of package-run.sh, against stand-ins for the installer, the package, launchd, codesign and the installed
# pledge. It runs on any system. The copy of the script it runs has the system's paths under the test's own directory. It
# shows nothing of macOS, of the package or of pledge: that is what the script is for. It shows which steps each part runs
# and which of them use sudo, that the parts need no value, what is kept between them, and that only a package the script
# installed is taken away.
#   sh crates/p-ledge/mac/hand-test/tests/package-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
T=$(mktemp -d "${TMPDIR:-/tmp}/package-run-test.XXXXXX") || exit 2
T=$(cd "$T" && pwd -P) || exit 2
trap 'rm -rf "${T:?}"' EXIT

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
      *) printf '%s\n' com.apple.application-identifier keychain-access-groups com.apple.developer.team-identifier TESTTEAM00.$HOLDER ;;
    esac ;;
  "--display "*)
    case "\$3" in *holder.app) id=$HOLDER ;; */pledge.app) id=de.c-it-work.procession.pledge.app ;; *dialog) id=de.c-it-work.procession.dialog ;; *) id=de.c-it-work.procession.pledge ;; esac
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
    exec sleep 60 ;;
esac
S
chmod +x "$T/pledge"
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
: > "$SYS/Applications/pledge.app/Contents/MacOS/pledge-app"
mkdir -p "$T/home/Library/Application Support/p-reserve"
: > "$T/home/Library/Application Support/p-reserve/p-reserve.sock"
for id in $HOLDER.asking $HOLDER.automatic de.c-it-work.procession.pledge.serve de.c-it-work.procession.preserve.serve; do
  : > "$SYS/Library/LaunchAgents/\$id.plist"; : > "$F/loaded.\$id"
done
echo 100 > "$F/pid"
cat > "\$lib/uninstall.sh" <<U
rm -rf "$SYS/Applications/pledge.app" "$SYS/usr/local/libexec/pledge" "$SYS/usr/local/bin/pledge" "$SYS/usr/local/bin/pact" "$SYS/usr/local/bin/preserve"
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
stub pgrep <<'S'
#!/bin/sh
case "$2" in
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
go() { rm -f "$F/sudo.log"; sleep 1; HOME=$T/home TMPDIR=$T PATH="$T/stubs:$PATH" sh "$RUN" "$@" > "$T/out" 2>&1 < /dev/null; }
installed() { test -e "$SYS/usr/local/libexec/pledge/uninstall.sh"; }
sudos() { cat "$F/sudo.log" 2> /dev/null | wc -l | tr -d ' '; }
steps() { sed -n 's/^== step //p' "$T/out" | tr '\n' ' '; }
nothing_left() { ! installed && ! test -e "$STATE" && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1; }
ALL="1 2 3 4 5 6 7 8 9 10 11 12 39 40 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 "

go; rc=$?
check "a whole run without a value: tag, package, team and profile are found, every step as expected" \
  'test "$rc" -eq 0 && test "$(steps)" = "$ALL" && grep -q "release holder.provisionprofile" "$T/out"'
check "it leaves nothing, so that the next run starts" nothing_left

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
check "a part it does not have: refused" 'grep -q "\-\-phase is install, checks or remove" "$T/out"'

go --phase install; rc=$?
check "install: steps 1 to 5 with sudo, and the package stays" \
  'test "$rc" -eq 0 && test "$(steps)" = "1 2 3 4 5 " && test "$(sudos)" = 2 && installed && test -f "$STATE"'
go --phase install
check "install again: refused, the package stays" 'grep -q "an earlier run left something" "$T/out" && installed'
go --phase checks; rc=$?
check "checks: steps 6 to 30 and 37 to 40, no sudo, the package stays with its services loaded" \
  'test "$rc" -eq 0 && test "$(steps)" = "6 7 8 9 10 11 12 39 40 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 37 " && test "$(sudos)" = 0 && installed && test -e "$F/loaded.$HOLDER.asking" && ! ls -d "$T"/pledge-package.* > /dev/null 2>&1'
go --phase remove; rc=$?
check "remove: steps 31 to 36, and nothing is left" 'test "$rc" -eq 0 && test "$(steps)" = "31 32 33 34 35 36 " && test "$(sudos)" = 1 && nothing_left'

go --phase install
: > "$F/app-entitled"
go --phase checks; rc=$?
check "an installed app that carries an entitlement differs" 'test "$rc" -eq 1 && grep -q "40: differs: " "$T/out"'
rm "$F/app-entitled"
go --undo

go --phase install
go --undo; rc=$?
check "undo between the parts takes the package away" 'test "$rc" -eq 0 && nothing_left'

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
