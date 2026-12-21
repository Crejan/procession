#!/bin/sh
# Tests of the three scripts the package of a release runs as root (crates/p-ledge/mac/package: preinstall, postinstall,
# uninstall.sh), on any machine, against a model of launchctl, stat, id, pkgutil, tccutil, tmutil, umount and plutil that
# writes down the calls that change something:
#   sh ci/package/tests/scripts-test.sh
# What it protects: pledge serve is loaded after the key holder's two services and ended before them, a script that cannot
# load or end something still ends with status 0 (the installation never fails for it), nobody at the console means no call
# to the person's launchctl domain, and the removal takes the property list of pledge serve away with the others. preserve's
# snapshot helper, a daemon of the system, is loaded, ended and removed whoever is logged in. Of /Applications the removal
# takes pledge's app alone, and a bundle of that name that is another's stays. preserve serve is loaded after
# pledge serve, ended before the helper, and removed with its property list. WHAT THIS DOES NOT TEST: that
# launchctl on a Mac takes these arguments and loads what the property lists name; that is the hand run, hand-test/package-run.sh.
# And, as the_mac_build_names_the_sdk_it_asks_about, that package.sh names the SDK in each question it asks of xcrun (a stand-in for
# xcrun refuses an unnamed one where Xcode is given as DEVELOPER_DIR and the Command Line Tools are selected); that the Mac
# then builds is the next candidate's run.
# Nor the removal of the snapshots a helper's record names: the hand checks of the helper's record.
# Each script runs as a copy in which the paths of the system (the PATH line, /Applications, /Library, /usr/local, /private/var) lie in a
# directory of its own; it writes only there, in a directory under $TMPDIR that it removes at the end.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
PKG=$HERE/../../../crates/p-ledge/mac/package
T=$(mktemp -d "${TMPDIR:-/tmp}/package-scripts-test.XXXXXX") || { echo "STOP: cannot make a directory"; exit 2; }
trap 'rm -rf "${T:?}"' EXIT
FAILED=0
ok() { echo "PASS: $*"; }
bad() { FAILED=1; echo "FAIL: $*"; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got '$2', wanted '$3'"; fi; }

HOLDER=de.c-it-work.procession.pledge.holder
SERVE=de.c-it-work.procession.pledge.serve
PRESERVE=de.c-it-work.procession.preserve
PRESERVE_HELPER=$PRESERVE.helper
PRESERVE_SERVE=$PRESERVE.serve

# The model: what each script finds first on its PATH.
mkdir "$T/bin" || exit 2
cat > "$T/bin/launchctl" <<'FAKE'
#!/bin/sh
echo "launchctl $*" >> "$MODEL/calls"
case "$1 $*" in
  "bootstrap "*"$FAIL_LOAD"*) [ -n "$FAIL_LOAD" ] && exit 5 ;;
esac
exit 0
FAKE
cat > "$T/bin/stat" <<'FAKE'
#!/bin/sh
echo "${CONSOLE_USER:-501}"
FAKE
cat > "$T/bin/id" <<'FAKE'
#!/bin/sh
echo "${WHO:-0}"
FAKE
# The scripts' PATH ends in /usr/bin and /bin, where a Mac has the real ones: each tool they call that changes the system
# is in the model, so that a run on a Mac reaches none of them.
cat > "$T/bin/plutil" <<'FAKE'
#!/bin/sh
# It reads only, so it is not among the calls. The identifier of a bundle's Info.plist: in the model the file holds nothing else.
case "$*" in *CFBundleIdentifier*) for last; do :; done; cat "$last" 2> /dev/null ;; esac
FAKE
for tool in pkgutil tccutil tmutil umount; do
  printf '#!/bin/sh\necho "%s $*" >> "$MODEL/calls"\n' "$tool" > "$T/bin/$tool" || exit 2
done
chmod 0755 "$T"/bin/*

# prepare: a fresh model with the files a package puts there.
prepare() {
  MODEL=$T/model; rm -rf "$MODEL"
  mkdir -p "$MODEL/LaunchAgents" "$MODEL/LaunchDaemons" "$MODEL/bin" "$MODEL/libexec/pledge/pledge-key-holder.app" \
    "$MODEL/libexec/preserve" || exit 2
  : > "$MODEL/LaunchDaemons/$PRESERVE_HELPER.plist"; : > "$MODEL/libexec/preserve/preserve-helper"
  : > "$MODEL/calls"
  for label in "$HOLDER.asking" "$HOLDER.automatic" "$SERVE" "$PRESERVE_SERVE"; do : > "$MODEL/LaunchAgents/$label.plist"; done
  : > "$MODEL/bin/pledge"; : > "$MODEL/bin/pact"; : > "$MODEL/bin/preserve"; : > "$MODEL/libexec/pledge/pledge-dialog"
  : > "$MODEL/libexec/pledge/uninstall.sh"
  mkdir -p "$MODEL/Applications/pledge.app/Contents" "$MODEL/Applications/other.app" || exit 2
  echo de.c-it-work.procession.pledge.app > "$MODEL/Applications/pledge.app/Contents/Info.plist"
  mkdir -p "$MODEL/Applications/preserve.app/Contents" || exit 2
  echo de.c-it-work.procession.preserve.app > "$MODEL/Applications/preserve.app/Contents/Info.plist"
  export MODEL
}
# script NAME: a copy of the package's script with the system's paths moved into the model.
script() {
  sed -e "s|^PATH=.*|PATH=$T/bin:/usr/bin:/bin|" -e "s|/Library/LaunchAgents|$MODEL/LaunchAgents|g" \
    -e "s|/Library/LaunchDaemons|$MODEL/LaunchDaemons|g" -e "s|/usr/local/libexec/preserve|$MODEL/libexec/preserve|g" \
    -e "s|/private/var/|$MODEL/var/|g" -e "s|/Applications/|$MODEL/Applications/|g" \
    -e "s|^LIBEXEC=.*|LIBEXEC=$MODEL/libexec/pledge|" -e "s|/usr/local/bin|$MODEL/bin|g" "$PKG/$1" > "$MODEL/$1" || exit 2
}
# run NAME: runs it; its words in $MODEL/out, its status in $RC.
run() { script "$1"; sh "$MODEL/$1" > "$MODEL/out" 2>&1 < /dev/null; RC=$?; }
calls() { sed 's/^launchctl //' "$MODEL/calls" | tr '\n' ';'; }

echo "== postinstall"
prepare; FAIL_LOAD=''; export FAIL_LOAD; run postinstall
HELPER_LOADED="bootout system/$PRESERVE_HELPER;bootstrap system $MODEL/LaunchDaemons/$PRESERVE_HELPER.plist;"
same "loads the snapshot helper, the holder's two services, pledge serve and then preserve serve, each after ending an earlier one, and exits 0" "$RC $(calls)" \
  "0 ${HELPER_LOADED}bootout gui/501/$HOLDER.asking;bootstrap gui/501 $MODEL/LaunchAgents/$HOLDER.asking.plist;bootout gui/501/$HOLDER.automatic;bootstrap gui/501 $MODEL/LaunchAgents/$HOLDER.automatic.plist;bootout gui/501/$SERVE;bootstrap gui/501 $MODEL/LaunchAgents/$SERVE.plist;bootout gui/501/$PRESERVE_SERVE;bootstrap gui/501 $MODEL/LaunchAgents/$PRESERVE_SERVE.plist;"
grep -q "loaded $SERVE for the user 501" "$MODEL/out" && ok "it says that pledge serve was loaded" || bad "no line that pledge serve was loaded"
prepare; rm "$MODEL/LaunchAgents/$SERVE.plist"; FAIL_LOAD=''; run postinstall
same "a property list that is not there is said, the others are loaded, and the status is 0" "$RC $(calls | grep -c "$SERVE")" "0 0"
grep -q "$SERVE.plist is not there" "$MODEL/out" && ok "it names the property list that is not there" || bad "no line for the missing property list"
prepare; FAIL_LOAD=$SERVE; export FAIL_LOAD; run postinstall
same "a load that fails is no failure of the installation" "$RC" 0
grep -q "could not load $SERVE for the user 501: it loads at the next login" "$MODEL/out" && ok "it says that pledge serve loads at the next login" || bad "no line for the failed load"
FAIL_LOAD=''; export FAIL_LOAD
prepare; CONSOLE_USER=0; export CONSOLE_USER; run postinstall
same "with nobody at the console only the snapshot helper is loaded and the status is 0" "$RC $(calls)" "0 $HELPER_LOADED"
unset CONSOLE_USER

echo "== preinstall"
prepare; run preinstall
same "ends preserve serve, the snapshot helper, then pledge serve before the key holder's two services" "$RC $(calls)" "0 bootout gui/501/$PRESERVE_SERVE;bootout system/$PRESERVE_HELPER;bootout gui/501/$SERVE;bootout gui/501/$HOLDER.asking;bootout gui/501/$HOLDER.automatic;"
prepare; CONSOLE_USER=0; export CONSOLE_USER; run preinstall
same "with nobody at the console only the snapshot helper is ended" "$RC $(calls)" "0 bootout system/$PRESERVE_HELPER;"
unset CONSOLE_USER

echo "== uninstall.sh"
prepare; WHO=501; export WHO; run uninstall.sh
same "not as root it stops with status 2 and touches nothing" "$RC $(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ') [$(calls)]" "2 4 []"
WHO=0; export WHO
prepare; run uninstall.sh
same "ends preserve serve and the snapshot helper, resets Full Disk Access of the two, then ends pledge serve before the holder's two services" "$RC $(calls | sed 's/pkgutil.*//')" "0 bootout gui/501/$PRESERVE_SERVE;bootout system/$PRESERVE_HELPER;tccutil reset SystemPolicyAllFiles $PRESERVE;tccutil reset SystemPolicyAllFiles $PRESERVE_HELPER;bootout gui/501/$SERVE;bootout gui/501/$HOLDER.asking;bootout gui/501/$HOLDER.automatic;"
same "removes all four property lists" "$(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ')" 0
same "removes the snapshot helper, its property list and its directory" "$(ls "$MODEL/LaunchDaemons" | wc -l | tr -d ' ') $([ -e "$MODEL/libexec/preserve" ] && echo there || echo gone)" "0 gone"
same "removes the programs and the holder and the dialog, and the directory of pledge" "$(ls "$MODEL/bin" | wc -l | tr -d ' ') $([ -e "$MODEL/libexec/pledge" ] && echo there || echo gone)" "0 gone"
grep -q "pledge package: removed" "$MODEL/out" && ok "it says that the package is removed" || bad "no line that the package is removed"
# uninstall_removes_only_pledges_own_app: the next two checks. uninstall_removes_only_preserves_own_app: the first of them
# and the third.
same "removes the two apps and nothing else of Applications" "$(ls "$MODEL/Applications" | tr '\n' ' ')" "other.app "
prepare; echo org.example.other > "$MODEL/Applications/pledge.app/Contents/Info.plist"; run uninstall.sh
same "a pledge.app that is another's stays, and the removal goes on" "$RC $(ls "$MODEL/Applications" | tr '\n' ' ')" "0 other.app pledge.app "
prepare; echo org.example.other > "$MODEL/Applications/preserve.app/Contents/Info.plist"; run uninstall.sh
same "a preserve.app that is another's stays, and the removal goes on" "$RC $(ls "$MODEL/Applications" | tr '\n' ' ')" "0 other.app preserve.app "
prepare; CONSOLE_USER=0; export CONSOLE_USER; run uninstall.sh
same "with nobody at the console the property lists still go and nothing of a person is ended" "$RC $(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ') [$(calls | tr ';' '\n' | grep 'bootout gui')]" "0 0 []"
unset CONSOLE_USER

echo "== the_mac_build_names_the_sdk_it_asks_about"
# package.sh as darwin, up to the line where it stops for an untracked file, which lies after every question it asks of Xcode and
# the SDK. The stand-in xcrun refuses a --show-sdk-* question that names no SDK where DEVELOPER_DIR is set and is not the
# selected directory, as the Mac did on 2026-12-16 (Xcode in /Applications, the Command Line Tools selected).
PK=$T/pk; PKB=$T/pkbin
mkdir -p "$PK/ci/package" "$PKB" "$T/xcode" || exit 2
cp "$HERE/../package.sh" "$PK/ci/package/package.sh" || exit 2
: > "$PK/Cargo.lock"
( cd "$PK" && git init -q . && git add . && git -c user.name=t -c user.email=t@example.org commit -q -m start && : > stray ) || exit 2
printf '#!/bin/sh\ncase "$1" in -s) echo Darwin ;; -m) echo arm64 ;; *) echo Darwin ;; esac\n' > "$PKB/uname"
# On a Mac /usr/bin/git is an xcrun shim that fails where DEVELOPER_DIR names a directory that is no Developer directory, as
# the stand-in for Xcode's does here: the real git runs with DEVELOPER_DIR unset.
printf '#!/bin/sh\nunset DEVELOPER_DIR\nexec %s "$@"\n' "$(command -v git)" > "$PKB/git"
printf '#!/bin/sh\necho 27.2.1\n' > "$PKB/sw_vers"
printf '#!/bin/sh\necho "Xcode 27.3"; echo "Build version 26C57"\n' > "$PKB/xcodebuild"
printf '#!/bin/sh\necho MACOSX_DEPLOYMENT_TARGET=11.0\n' > "$PKB/rustc"
printf '#!/bin/sh\nexit 1\n' > "$PKB/cargo"
cat > "$PKB/xcrun" <<'FAKE'
#!/bin/sh
echo "xcrun $*" >> "$MODEL/xcrun-calls"
named=no
for a in "$@"; do [ "$a" = --sdk ] && named=yes; done
case "$*" in
  *--show-sdk-*)
    if [ "$named" = no ] && [ -z "${SDKROOT:-}" ] && [ -n "${DEVELOPER_DIR:-}" ] && [ "$DEVELOPER_DIR" != "$SELECTED_DIR" ]; then
      echo "xcodebuild: error: SDK /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk cannot be located" >&2
      echo "xcrun: error: unable to lookup item SDKVersion in that SDK" >&2
      exit 1
    fi
    case "$*" in *--show-sdk-path*) echo /stand-in/MacOSX.sdk ;; *--show-sdk-build-version*) echo 26C57 ;; *) echo 27.3 ;; esac ;;
  *) exit 1 ;;
esac
FAKE
chmod 0755 "$PKB"/* || exit 2
prepare; : > "$MODEL/xcrun-calls"
( cd "$PK" && env -u SDKROOT PATH="$PKB:$PATH" DEVELOPER_DIR="$T/xcode" SELECTED_DIR=/Library/Developer/CommandLineTools MODEL="$MODEL" \
    sh ci/package/package.sh pledge > "$MODEL/out" 2>&1 < /dev/null )
same "with Xcode given and the Command Line Tools selected package.sh gets past its questions about the SDK, to the next check" \
  "$(sed -n 's/^STOP: \(there are untracked files\).*/\1/p' "$MODEL/out")" "there are untracked files"

if [ "$FAILED" = 0 ]; then echo "all as expected"; exit 0; fi
echo "something differs"
exit 1
