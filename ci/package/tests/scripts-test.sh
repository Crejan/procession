#!/bin/sh
# Tests of the three scripts the package of a release runs as root (crates/p-ledge/mac/package: preinstall, postinstall,
# uninstall.sh), on any machine, against a model of launchctl, stat, id and pkgutil that writes down its calls:
#   sh ci/package/tests/scripts-test.sh
# What it protects: pledge serve is loaded after the key holder's two services and ended before them, a script that cannot
# load or end something still ends with status 0 (the installation never fails for it), nobody at the console means no call
# to launchctl, and the removal takes the property list of pledge serve away with the others. WHAT THIS DOES NOT TEST: that
# launchctl on a Mac takes these arguments and loads what the property lists name; that is the hand run, hand-test/package-run.sh.
# Each script runs as a copy in which the paths of the system (the PATH line, /Library/LaunchAgents, /usr/local) lie in a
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
cat > "$T/bin/pkgutil" <<'FAKE'
#!/bin/sh
echo "pkgutil $*" >> "$MODEL/calls"
FAKE
chmod 0755 "$T/bin/launchctl" "$T/bin/stat" "$T/bin/id" "$T/bin/pkgutil"

# prepare: a fresh model with the files a package puts there.
prepare() {
  MODEL=$T/model; rm -rf "$MODEL"
  mkdir -p "$MODEL/LaunchAgents" "$MODEL/bin" "$MODEL/libexec/pledge/pledge-key-holder.app" || exit 2
  : > "$MODEL/calls"
  for label in "$HOLDER.asking" "$HOLDER.automatic" "$SERVE"; do : > "$MODEL/LaunchAgents/$label.plist"; done
  : > "$MODEL/bin/pledge"; : > "$MODEL/bin/pact"; : > "$MODEL/bin/preserve"; : > "$MODEL/libexec/pledge/pledge-dialog"
  : > "$MODEL/libexec/pledge/uninstall.sh"
  export MODEL
}
# script NAME: a copy of the package's script with the system's paths moved into the model.
script() {
  sed -e "s|^PATH=.*|PATH=$T/bin:/usr/bin:/bin|" -e "s|/Library/LaunchAgents|$MODEL/LaunchAgents|g" \
    -e "s|^LIBEXEC=.*|LIBEXEC=$MODEL/libexec/pledge|" -e "s|/usr/local/bin|$MODEL/bin|g" "$PKG/$1" > "$MODEL/$1" || exit 2
}
# run NAME: runs it; its words in $MODEL/out, its status in $RC.
run() { script "$1"; sh "$MODEL/$1" > "$MODEL/out" 2>&1 < /dev/null; RC=$?; }
calls() { sed 's/^launchctl //' "$MODEL/calls" | tr '\n' ';'; }

echo "== postinstall"
prepare; FAIL_LOAD=''; export FAIL_LOAD; run postinstall
same "loads the holder's two services and then pledge serve, each after ending an earlier one, and exits 0" "$RC $(calls)" \
  "0 bootout gui/501/$HOLDER.asking;bootstrap gui/501 $MODEL/LaunchAgents/$HOLDER.asking.plist;bootout gui/501/$HOLDER.automatic;bootstrap gui/501 $MODEL/LaunchAgents/$HOLDER.automatic.plist;bootout gui/501/$SERVE;bootstrap gui/501 $MODEL/LaunchAgents/$SERVE.plist;"
grep -q "loaded $SERVE for the user 501" "$MODEL/out" && ok "it says that pledge serve was loaded" || bad "no line that pledge serve was loaded"
prepare; rm "$MODEL/LaunchAgents/$SERVE.plist"; FAIL_LOAD=''; run postinstall
same "a property list that is not there is said, the others are loaded, and the status is 0" "$RC $(calls | grep -c "$SERVE")" "0 0"
grep -q "$SERVE.plist is not there" "$MODEL/out" && ok "it names the property list that is not there" || bad "no line for the missing property list"
prepare; FAIL_LOAD=$SERVE; export FAIL_LOAD; run postinstall
same "a load that fails is no failure of the installation" "$RC" 0
grep -q "could not load $SERVE for the user 501: it loads at the next login" "$MODEL/out" && ok "it says that pledge serve loads at the next login" || bad "no line for the failed load"
FAIL_LOAD=''; export FAIL_LOAD
prepare; CONSOLE_USER=0; export CONSOLE_USER; run postinstall
same "with nobody at the console launchctl is not called and the status is 0" "$RC [$(calls)]" "0 []"
unset CONSOLE_USER

echo "== preinstall"
prepare; run preinstall
same "ends pledge serve before the key holder's two services" "$RC $(calls)" "0 bootout gui/501/$SERVE;bootout gui/501/$HOLDER.asking;bootout gui/501/$HOLDER.automatic;"
prepare; CONSOLE_USER=0; export CONSOLE_USER; run preinstall
same "with nobody at the console nothing is ended" "$RC [$(calls)]" "0 []"
unset CONSOLE_USER

echo "== uninstall.sh"
prepare; WHO=501; export WHO; run uninstall.sh
same "not as root it stops with status 2 and touches nothing" "$RC $(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ') [$(calls)]" "2 3 []"
WHO=0; export WHO
prepare; run uninstall.sh
same "ends pledge serve before the holder's two services" "$RC $(calls | sed 's/pkgutil.*//')" "0 bootout gui/501/$SERVE;bootout gui/501/$HOLDER.asking;bootout gui/501/$HOLDER.automatic;"
same "removes all three property lists" "$(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ')" 0
same "removes the programs and the holder and the dialog, and the directory of pledge" "$(ls "$MODEL/bin" | wc -l | tr -d ' ') $([ -e "$MODEL/libexec/pledge" ] && echo there || echo gone)" "0 gone"
grep -q "pledge package: removed" "$MODEL/out" && ok "it says that the package is removed" || bad "no line that the package is removed"
prepare; CONSOLE_USER=0; export CONSOLE_USER; run uninstall.sh
same "with nobody at the console the property lists still go and nothing is ended" "$RC $(ls "$MODEL/LaunchAgents" | wc -l | tr -d ' ') $(calls | grep -c bootout)" "0 0 0"
unset CONSOLE_USER

if [ "$FAILED" = 0 ]; then echo "all as expected"; exit 0; fi
echo "something differs"
exit 1
