#!/bin/sh
# The operator's hand test of the package of a release on a Mac as one run: the signed and notarized package that
# ci/package/sign-mac.sh makes is installed, looked at, pledge serve as the launch agent the package loads is looked at and
# ended, pledge is started against the key holder and the dialog built into it, the installed pledge.app and preserve.app
# are each let in by that release's pledge and a copy of each app's program signed ad hoc is not, and the package is taken
# away again, with one record of it. A pledge serve running in a Terminal holds the same sockets as the launch agent's: end
# it first. ../../doc/package-on-a-mac.md says what each step runs and shows. The
# commands and the expected words are listed below, and --check-pages holds each to the row of its step. It makes no key and
# removes none. The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), from crates/p-ledge/mac:
#   sh hand-test/package-run.sh
#   sh hand-test/package-run.sh --undo
#   sh hand-test/package-run.sh --check-pages     (on any machine; runs nothing of the test)
# It takes no value: the release is the tag release-* on the checkout's commit, the package the one sign-mac.sh made of it,
# the team that of the keychain's Developer ID Application identity. The key holder's profile is the one the build
# scripts' values name (~/procession-archives/mac-release.values, holder_profile=), else the one doc/mvp-install.md,
# section 2, keeps, else the downloaded one for that team's holder; it is asked for only where none of them has it. Where
# there are several of one, one question asks for its number. --package, --holder-profile, --team and --tag name them for a
# test.
#
# In parts, so that other checks run while the package is installed:
#   sh hand-test/package-run.sh --phase install    steps 1 to 5; asks for the password of sudo
#   sh hand-test/package-run.sh --phase checks     steps 6 to 30, 37 to 40, 44 and 45; asks nothing; the package stays
#                                                  installed, its services loaded
#   sh hand-test/package-run.sh --phase app        steps 41 to 43 and 37; a person presses one button in pledge's app and
#                                                  confirms the system's prompt (about 2 minutes, an estimate); the
#                                                  package stays installed
#   sh hand-test/package-run.sh --phase preserve-app
#                                                  steps 46, 47, 48 and 37; a person opens the Setup pane of preserve's app
#                                                  twice and says what it shows, then says whether its window is drawn
#                                                  (about 3 minutes, an estimate); the package stays installed
#   sh hand-test/package-run.sh --phase remove     steps 31 to 36; the password of sudo, if it asks again
# Each part writes its own record. A part that stops takes the package away, as a whole run does.
# Exit code: 0 every step as expected or to see, or the undo or the check is done; 1 a step differed, the run stopped,
# something is left, or the page and this script differ; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
MAC=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$MAC/../../.." && pwd -P) || exit 2
PAGE=$MAC/../doc/package-on-a-mac.md
. "$HERE/found.sh" || exit 2

HOLDER_ID=de.c-it-work.procession.pledge.holder
SERVE_ID=de.c-it-work.procession.pledge.serve
PRESERVE_SERVE_ID=de.c-it-work.procession.preserve.serve
LIB=/usr/local/libexec/pledge
APP=/Applications/pledge.app
PAPP=/Applications/preserve.app
PLAN="1 2 3 4 5 6 7 8 9 10 11 12 39 40 44 45 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 41 42 43 46 47 48 31 32 33 34 35 36 37"
# The parts of --phase. Step 37 removes the directory that the checks use, so it ends them.
PLAN_INSTALL="1 2 3 4 5"
PLAN_CHECKS="6 7 8 9 10 11 12 39 40 44 45 13 14 38 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 37"
PLAN_APP="41 42 43 37"
PLAN_PRESERVE_APP="46 47 48 37"
PLAN_REMOVE="31 32 33 34 35 36"
# How long steps 42 and 47 wait for what the person's press does.
PATIENCE=$HANG_GUARD
BLOCK_HEADING='## The values and the state directory'

# What a step runs and what it expects: the step, a dot and a name. Each stands in backquotes in the row of that step on the
# page.
words() {
  cat <<'WORDS'
1.run pkgutil --check-signature $PKG
1.status Status: signed by a developer certificate issued by Apple for distribution
1.installer Developer ID Installer:
1.stamp Signed with a trusted timestamp on:
2.run spctl --assess --type install --verbose $PKG
2.accepted accepted
2.source source=Notarized Developer ID
3.run ls -d $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /usr/local/bin/pledge $APP $PAPP
3.none No such file or directory
4.run sudo installer -pkg $PKG -target /
4.done installer: The install was successful.
4.applications ls -ld /Applications
5.run sudo grep 'pledge package:' /var/log/install.log
5.asking pledge package: loaded de.c-it-work.procession.pledge.holder.asking for the user
5.automatic pledge package: loaded de.c-it-work.procession.pledge.holder.automatic for the user
5.serve pledge package: loaded de.c-it-work.procession.pledge.serve for the user
5.preserve pledge package: loaded de.c-it-work.procession.preserve.serve for the user
6.run ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-key-holder.app $LIB/pledge-dialog $LIB/uninstall.sh /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist /Library/LaunchAgents/$SERVE_ID.plist /Library/LaunchAgents/$PRESERVE_SERVE_ID.plist /usr/local/bin/pledge
6.owner root
7.run codesign --verify --strict --verbose=2 /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB/pledge-dialog $LIB/pledge-key-holder.app
7.valid valid on disk
7.satisfies satisfies its Designated Requirement
8.run codesign --display --verbose=4 $LIB/pledge-key-holder.app
8.identifier Identifier=
8.team TeamIdentifier=
8.flags flags=0x10000(runtime)
8.authority Authority=Developer ID Application:
8.timestamp Timestamp=
9.run codesign --display --verbose=4 $LIB/pledge-dialog
9.identifier Identifier=de.c-it-work.procession.dialog
9.flags flags=0x10000(runtime)
9.timestamp Timestamp=
10.run codesign --display --verbose=4 /usr/local/bin/pledge
10.identifier Identifier=de.c-it-work.procession.pledge
10.flags flags=0x10000(runtime)
10.timestamp Timestamp=
11.run codesign --display --entitlements - $LIB/pledge-key-holder.app
11.application com.apple.application-identifier
11.groups keychain-access-groups
11.team com.apple.developer.team-identifier
11.never get-task-allow
12.run cmp $HOLDER_PROFILE $LIB/pledge-key-holder.app/Contents/embedded.provisionprofile
39.run ls -ld $APP $APP/Contents/Info.plist $APP/Contents/MacOS/pledge-app $APP/Contents/Resources/pledge.icns; codesign --verify --strict --verbose=2 $APP; codesign --display --verbose=4 $APP
39.owner root
39.valid valid on disk
39.satisfies satisfies its Designated Requirement
39.identifier Identifier=de.c-it-work.procession.pledge.app
39.flags flags=0x10000(runtime)
39.authority Authority=Developer ID Application:
39.timestamp Timestamp=
40.run codesign --display --entitlements - $APP
40.key [Key]
40.xml <key>
44.run ls -ld $PAPP $PAPP/Contents/Info.plist $PAPP/Contents/MacOS/preserve-app $PAPP/Contents/Resources/preserve.icns; codesign --verify --strict --verbose=2 $PAPP; codesign --display --verbose=4 $PAPP
44.identifier Identifier=de.c-it-work.procession.preserve.app
45.run codesign --display --entitlements - $PAPP
13.run launchctl print gui/$(id -u)/$HOLDER_ID.asking
13.idle state = not running
13.program program =
13.missing Could not find service
14.run launchctl print gui/$(id -u)/$HOLDER_ID.automatic
38.run launchctl print gui/$(id -u)/$PRESERVE_SERVE_ID; ls "$HOME/Library/Application Support/p-reserve"
38.running state = running
38.program program = /usr/local/bin/preserve
38.argument serve
38.socket p-reserve.sock
15.run launchctl print gui/$(id -u)/$SERVE_ID
15.running state = running
15.program program = /usr/local/bin/pledge
15.argument serve
16.run lsof -nP -a -p $JOB_PID -U
16.agent /pledge/agent.sock
16.control /pledge/control.sock
16.service /pledge/service.sock
17.run pgrep -fl pledge-key-holder
17.asking pledge-key-holder asking
17.automatic pledge-key-holder automatic
18.run launchctl kill SIGTERM gui/$(id -u)/$SERVE_ID
19.run launchctl print gui/$(id -u)/$SERVE_ID
19.running state = running
20.run launchctl bootout gui/$(id -u)/$SERVE_ID; sleep 2; pgrep -fl 'pledge serve'
21.run /usr/local/bin/pledge --version
21.says (release
22.run /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run
22.directories pledge: use these directories with every command:
22.notice pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.
22.serving pledge: serving. SSH agent socket:
23.run pgrep -fl pledge-key-holder
23.asking pledge-key-holder asking
23.automatic pledge-key-holder automatic
24.run /usr/local/bin/pledge status --state-dir $R/state --socket-dir $R/run
24.keys keys:
25.run kill $SERVE_PID; sleep 2; pgrep -fl pledge-key-holder
26.run printf '{"key_holder":"/usr/bin/true"}\n' > $R/state/config.json; chmod 600 $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run
26.names key_holder in config.json: it names a key holder program
26.cannot config.json cannot turn them off or name others
27.run printf '{"key_holder_service":"org.example.other.holder"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run
27.names key_holder_service in config.json: it names another key holder than the one built in
28.run printf '{"dialog":"/usr/bin/true"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run
28.names dialog in config.json: it names another dialog program than the one built in
29.run rm $R/state/config.json; launchctl bootout gui/$(id -u)/$HOLDER_ID.asking; launchctl bootout gui/$(id -u)/$HOLDER_ID.automatic; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run
29.notthere the key holder service is not there: it comes with the package
30.run launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.asking.plist; launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.automatic.plist; launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$SERVE_ID.plist
31.run sudo sh $LIB/uninstall.sh
31.removed pledge package: removed.
32.run ls -d /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist /Library/LaunchAgents/$SERVE_ID.plist /Library/LaunchAgents/$PRESERVE_SERVE_ID.plist $APP $PAPP
32.none No such file or directory
33.run launchctl print gui/$(id -u)/$HOLDER_ID.asking
33.gone Could not find service
34.run launchctl print gui/$(id -u)/$SERVE_ID; launchctl print gui/$(id -u)/$PRESERVE_SERVE_ID
34.gone Could not find service
35.run pgrep -fl 'pledge serve'
36.run pkgutil --pkg-info de.c-it-work.procession.pkg
36.none No receipt for 'de.c-it-work.procession.pkg' found at '/'.
37.run rm -r $R
41.rule pledge: control socket: only programs signed by team
41.run /usr/local/bin/pledge programs block /usr/bin/example-one --state-dir $R/state --socket-dir $R/run; /usr/local/bin/pledge programs list --state-dir $R/state --socket-dir $R/run
41.blocked blocked  /usr/bin/example-one
42.run open -n $APP --args --socket-dir $R/run
42.read /usr/local/bin/pledge history --state-dir $R/state --socket-dir $R/run
42.forgotten event program-forgotten program=/usr/bin/example-one
42.dropped control socket: a connection was dropped
43.run mkdir $R/copy && cp $APP/Contents/MacOS/pledge-app $R/copy/pledge-app && codesign --force --sign - --identifier de.c-it-work.procession.pledge.app $R/copy/pledge-app && codesign --display --verbose=4 $R/copy/pledge-app
43.adhoc Signature=adhoc
43.identifier Identifier=de.c-it-work.procession.pledge.app
43.start $R/copy/pledge-app --socket-dir $R/run
43.dropped control socket: a connection was dropped: it is not code that holds a Developer ID signature
43.remove rm -r $R/copy
46.run open -n $PAPP --args --pledge-socket-dir $R/run --socket-dir $R/none
46.answers pledge answers.
46.nobackup The site states no backup for you.
47.run mkdir $R/copy && cp $PAPP/Contents/MacOS/preserve-app $R/copy/preserve-app && codesign --force --sign - --identifier de.c-it-work.procession.preserve.app $R/copy/preserve-app && codesign --display --verbose=4 $R/copy/preserve-app
47.identifier Identifier=de.c-it-work.procession.preserve.app
47.start $R/copy/preserve-app --pledge-socket-dir $R/run --socket-dir $R/none
48.run open -n $PAPP
48.panes Backup, Snapshots, Jobs, Repository and Setup
WORDS
}

# w NAME: the words of NAME. A name this script uses and does not list is its fault.
w() {
  words | awk -v id="$1" '$1 == id { sub(/^[^ ]+ /, ""); print; found = 1 } END { exit !found }' && return
  echo "package-run.sh: no words are listed as $1" >&2
  kill -TERM $$
}

# rows: the rows of the steps, on the page.
rows() { sed -n '/^## The steps$/,/^## What it leaves$/p' "$PAGE" | grep -E '^\| [0-9]+ \|'; }

# block FILE HEADING: the lines of the first sh block under that heading.
block() {
  HEADING=$2 awk '$0 == ENVIRON["HEADING"] { under = 1; next }
    under && /^```sh$/ { inside = 1; next }
    inside && /^```$/ { exit }
    inside' "$1"
}

# -- the check of the page --------------------------------------------------------------------------------------------------
check_page() {
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/package-check.XXXXXX") || exit 2
  : > "$tmp/bad"
  on_page=$(rows | sed -E 's/^\| ([0-9]+) \|.*/\1/' | tr '\n' ' ')
  [ "$on_page" = "$PLAN " ] || printf '%s\n' "the steps of $PAGE are: $on_page" "the script runs: $PLAN" >> "$tmp/bad"
  for step in $PLAN; do
    grep -q "^s_$step()" "$HERE/package-run.sh" || echo "the script has no step s_$step" >> "$tmp/bad"
  done
  words | awk '{ name = $1; sub(/^[^ ]+ /, ""); print name "\t" $0 }' > "$tmp/words"
  cut -f 1 "$tmp/words" | sort | uniq -d | sed 's/^/listed twice: /' >> "$tmp/bad"
  tab=$(printf '\t')
  while IFS=$tab read -r name text; do
    step=${name%%.*}
    # A span on the page may end in a blank, as `program = ` does.
    rows | grep -E "^\| $step \|" | grep -qF -e "\`$text\`" -e "\`$text \`" \
      || echo "$name: the row of step $step has no \`$text\`" >> "$tmp/bad"
    grep -qE "w $name([^A-Za-z0-9]|\$)" "$HERE/package-run.sh" || echo "$name: listed and not used" >> "$tmp/bad"
  done < "$tmp/words"
  grep -oE 'w [0-9]+\.[a-z0-9]+' "$HERE/package-run.sh" | cut -d ' ' -f 2 | sort -u > "$tmp/used"
  while read -r name; do
    cut -f 1 "$tmp/words" | grep -qxF "$name" || echo "$name: used and not listed" >> "$tmp/bad"
  done < "$tmp/used"
  [ -n "$(block "$PAGE" "$BLOCK_HEADING")" ] || echo "no sh block under \"$BLOCK_HEADING\"" >> "$tmp/bad"
  if [ -s "$tmp/bad" ]; then
    cat "$tmp/bad"
    rm -rf "$tmp"
    echo "the page and the script differ"
    exit 1
  fi
  echo "the page and the script name the same steps, commands and words"
  rm -rf "$tmp"
  exit 0
}

# -- arguments -----------------------------------------------------------------------------------------------------------------
usage() {
  cat <<'USAGE'
usage, from crates/p-ledge/mac:
  sh hand-test/package-run.sh [--phase install|checks|app|preserve-app|remove]
      installs the package of the release on this commit, looks at it, starts pledge against it, has the two installed
      apps let in by it (a person acts in each), takes it away. It makes no key and removes none. With --phase, one of
      the five parts
  sh hand-test/package-run.sh --undo
      takes away what an earlier run left, and says what is still there
  sh hand-test/package-run.sh --check-pages
      compares the script with its page and runs nothing else
  For a test; without them they are found:
  --package PKG           the package sign-mac.sh made
  --holder-profile PATH   the file build-mac.sh and sign-mac.sh were given as --holder-profile
  --team TEAM             the team's ten characters; --tag TAG: the release, a tag of this checkout
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run PKG='' HOLDER_PROFILE='' TEAM='' TAG='' PHASE=all GIVEN=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --package) [ "$#" -ge 2 ] || refuse "--package needs the package's path"; PKG=$2; GIVEN=--package; shift 2 ;;
    --holder-profile) [ "$#" -ge 2 ] || refuse "--holder-profile needs a path"; HOLDER_PROFILE=$2; GIVEN=--holder-profile; shift 2 ;;
    --team) [ "$#" -ge 2 ] || refuse "--team needs the team's id"; TEAM=$2; GIVEN=--team; shift 2 ;;
    --tag) [ "$#" -ge 2 ] || refuse "--tag needs the release's tag"; TAG=$2; GIVEN=--tag; shift 2 ;;
    --phase) [ "$#" -ge 2 ] || refuse "--phase needs install, checks, app, preserve-app or remove"; PHASE=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --check-pages) check_page ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done
case "$PHASE" in
  all) STEPS=$PLAN ;;
  install) STEPS=$PLAN_INSTALL ;;
  checks) STEPS=$PLAN_CHECKS ;;
  app) STEPS=$PLAN_APP ;;
  preserve-app) STEPS=$PLAN_PRESERVE_APP ;;
  remove) STEPS=$PLAN_REMOVE ;;
  *) refuse "--phase is install, checks, app, preserve-app or remove" ;;
esac

[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/package.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"

# kept NAME: what the state file of an earlier part says of NAME.
kept() { sed -n "s/^$1='\(.*\)'\$/\1/p" "$STATE"; }

# find_values: what the run is about, where it was not given.
find_values() {
  found=$(mktemp -d "${TMPDIR:-/tmp}/hand-found.XXXXXX") || refuse "cannot make a temporary directory"
  if [ -z "$TAG" ]; then
    git -C "$ROOT" tag --points-at HEAD --list 'release-*' > "$found/tags" 2> /dev/null
    pick "$found/tags" "release tags on this commit" \
      || { rm -rf "$found"; refuse "no tag release-* is on this commit, or none was chosen: check out the release the package was made of"; }
    TAG=$PICKED
  fi
  [ -n "$PKG" ] || PKG=$HOME/procession-archives/$TAG/mac/release/procession-$TAG-arm64.pkg
  if [ -z "$TEAM" ]; then
    security find-identity -v -p codesigning > "$found/keychain" 2>&1
    developer_identities "$found/keychain" > "$found/developer"
    pick "$found/developer" "Developer ID Application identities" \
      || { rm -rf "$found"; refuse "no Developer ID Application identity was found or chosen: security find-identity -v -p codesigning"; }
    TEAM=$(team_of "${PICKED#* }")
  fi
  if [ -z "$HOLDER_PROFILE" ] && kept_holder_profile; then HOLDER_PROFILE=$PICKED; fi
  if [ -z "$HOLDER_PROFILE" ]; then
    echo "macOS may ask now whether Terminal may access the Downloads folder." >&2
    downloaded_profiles | awk -v want="$TEAM.$HOLDER_ID" '$1 == want' | cut -d ' ' -f 2- > "$found/profiles"
    if pick "$found/profiles" "profiles of the key holder in Downloads"; then HOLDER_PROFILE=$PICKED
    elif [ ! -s "$found/profiles" ]; then
      echo "No profile of the key holder is at $KEPT_PROFILE or in Downloads: the file build-mac.sh and sign-mac.sh were given." >&2
      printf 'Type its full path, then return: ' >&2
      read -r HOLDER_PROFILE || HOLDER_PROFILE=''
    fi
  fi
  rm -rf "$found"
}

R='' SERVE_PID='' INSTALLED=0 COMMIT12=''
if [ "$MODE" = run ]; then
  for tool in git pkgutil spctl installer codesign security launchctl pgrep cmp cksum sudo mktemp; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
  case "$PHASE" in all|app|preserve-app) command -v open > /dev/null 2>&1 || refuse "open is not installed" ;; esac
  git -C "$ROOT" diff --quiet HEAD 2> /dev/null || refuse "tracked files of the checkout are changed (git status): the run is for a commit"
  case "$PHASE" in
    all|install)
      [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh hand-test/package-run.sh --undo"
      find_values
      case "$TAG" in release-?*) ;; *) refuse "--tag is a tag release-*" ;; esac
      case "$TAG" in *[!A-Za-z0-9._-]*) refuse "--tag may hold letters, digits and . _ - only" ;; esac
      COMMIT12=$(git -C "$ROOT" rev-parse --verify --short=12 "refs/tags/$TAG^{commit}" 2> /dev/null) || refuse "this checkout has no tag $TAG"
      case "$PKG" in *"'"*) refuse "the package's path holds a quote: $PKG" ;; /*.pkg) ;; *) refuse "--package takes the absolute path of a .pkg" ;; esac
      [ -f "$PKG" ] && [ ! -L "$PKG" ] || refuse "$PKG is no file: the package of $TAG is made by ci/package/build-mac.sh and sign-mac.sh"
      case "$HOLDER_PROFILE" in *"'"*) refuse "the profile's path holds a quote: $HOLDER_PROFILE" ;; /*) ;; *) refuse "--holder-profile takes an absolute path" ;; esac
      [ -f "$HOLDER_PROFILE" ] && [ ! -L "$HOLDER_PROFILE" ] || refuse "$HOLDER_PROFILE is no file"
      printf '%s\n' "$TEAM" | grep -qx '[A-Z0-9]\{10\}' || refuse "--team is ten capital letters or digits" ;;
    checks|app|preserve-app|remove)
      [ -z "$GIVEN" ] || refuse "--phase $PHASE takes what --phase install wrote down, not $GIVEN"
      { [ -f "$STATE" ] && [ "$(kept INSTALLED)" = 1 ]; } || refuse "no package that this script installed: sh hand-test/package-run.sh --phase install first"
      PKG=$(kept PKG) HOLDER_PROFILE=$(kept HOLDER_PROFILE) TEAM=$(kept TEAM) TAG=$(kept TAG) COMMIT12=$(kept COMMIT12)
      INSTALLED=1
      [ -z "$(kept R)$(kept SERVE_PID)" ] || refuse "an earlier part left something: sh hand-test/package-run.sh --undo"
      if [ "$PHASE" = app ] && pgrep -f "$APP/Contents/MacOS/pledge-app" > /dev/null 2>&1; then
        refuse "pledge's app is running: quit it first (the key symbol in the menu bar, Quit)"
      fi
      if [ "$PHASE" = preserve-app ] && pgrep -f "$PAPP/Contents/MacOS/preserve-app" > /dev/null 2>&1; then
        refuse "preserve's app is running: quit it first (the drive symbol in the menu bar, Quit)"
      fi ;;
  esac
fi

RECORD=$RECORDS/package-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/package-run.XXXXXX") || refuse "cannot make a temporary directory"
: > "$WORK/verdicts"

STARTED=0 STEP='' RAN=' ' RC=0 DIFF=0 DIFFS=0 JOB_PID='' OLD_PID='' APP_READY=0 PAPP_READY=0

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }
quote() { sed 's/^/  | /' "$1" | tee -a "$RECORD"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  rm -rf "$WORK"
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

save() {
  for name in R INSTALLED SERVE_PID PKG HOLDER_PROFILE TEAM TAG COMMIT12; do
    eval "value=\${$name:-}"
    printf "%s='%s'\n" "$name" "$value"
  done > "$STATE"
}

# run LINE: shows it as the page has it and runs it as the shell reads it; RC its status, what it printed in $WORK/out.
run() {
  say "+ $1"
  : > "$WORK/out"
  echo 255 > "$WORK/rc"
  { ( eval "$1" ) < /dev/null 2>&1; echo "$?" > "$WORK/rc"; } | tee -a "$RECORD" "$WORK/out"
  [ -z "$(tail -c 1 "$WORK/out")" ] || say ""
  RC=$(cat "$WORK/rc")
  say "(exit $RC)"
}
# run_tty LINE: the same for a command that asks for sudo's password: it reads the terminal, which stays the person's.
run_tty() {
  say "+ $1"
  : > "$WORK/out"
  echo 255 > "$WORK/rc"
  { ( eval "$1" ) 2>&1; echo "$?" > "$WORK/rc"; } | tee -a "$RECORD" "$WORK/out"
  [ -z "$(tail -c 1 "$WORK/out")" ] || say ""
  RC=$(cat "$WORK/rc")
  say "(exit $RC)"
}

begin() { STEP=$1; DIFF=0; : > "$WORK/seen"; say ""; say "== step $STEP"; }
differ() { DIFF=1; DIFFS=$((DIFFS + 1)); say "differs: $*"; printf '%s: differs: %s\n' "$STEP" "$*" >> "$WORK/verdicts"; }
see() { say "to see: $*"; printf '%s: to see: %s\n' "$STEP" "$*" >> "$WORK/seen"; }
finish() {
  if [ "$DIFF" = 0 ]; then say "as expected"; echo "$STEP: as expected" >> "$WORK/verdicts"; fi
  cat "$WORK/seen" >> "$WORK/verdicts"
  RAN="$RAN$STEP "
  STEP=''
}

# stop WORDS: among the steps: then the undo, what was not run, status 1.
stop() {
  say "STOP: $*"
  if [ "$STARTED" = 0 ]; then say "NOT DONE: nothing was run"; leave 1; fi
  if [ -n "$STEP" ]; then
    printf '%s: STOP: %s\n' "$STEP" "$*" >> "$WORK/verdicts"
    cat "$WORK/seen" >> "$WORK/verdicts"
    RAN="$RAN$STEP "
  fi
  abandon "$1"
}

# said: what the last command printed, on one line.
said() {
  if [ -s "$WORK/out" ]; then grep -v '^$' "$WORK/out" | tail -n 4 | awk 'NR > 1 { printf " / " } { printf "%s", $0 } END { print "" }'
  else echo "nothing (exit $RC)"; fi
}
has() { grep -qF -- "$1" "$WORK/out"; }
expect() { has "$1" || differ "expected \"$1\"; it said: $(said)"; }
refuse_words() { ! has "$1" || differ "it said \"$1\": $(said)"; }
expect_silent() { { [ "$RC" = 0 ] && [ ! -s "$WORK/out" ]; } || differ "expected no output; it said: $(said) (exit $RC)"; }
# expect_count N WORDS: N lines hold WORDS.
expect_count() {
  found=$(grep -cF -- "$2" "$WORK/out")
  [ "$found" = "$1" ] || differ "expected $1 lines with \"$2\", found $found; it said: $(said)"
}
# must: the last command has to have succeeded, since nothing after it could run.
must() { [ "$RC" = 0 ] || stop "step $STEP failed (exit $RC): $(said)"; }

# -- the serving pledge ---------------------------------------------------------------------------------------------------------
# serve_start: pledge serve in the background; it has to say that it serves within 40 s (launchd starts the holders at its
# first messages).
serve_start() {
  cmd=$(w 22.run)
  say "+ $cmd &"
  : > "$WORK/serve.out"
  # exec: the background process is pledge itself, so that its id is the one to end.
  ( eval "exec $cmd" ) < /dev/null > "$WORK/serve.out" 2>&1 &
  SERVE_PID=$!
  save
  n=0
  while [ "$n" -lt "$HANG_GUARD" ]; do
    grep -qF "$(w 22.serving)" "$WORK/serve.out" && break
    kill -0 "$SERVE_PID" 2> /dev/null || break
    sleep 1; n=$((n + 1))
  done
  cp "$WORK/serve.out" "$WORK/out"
  quote "$WORK/serve.out"
}
serve_stop() {
  [ -n "$SERVE_PID" ] || return 0
  kill "$SERVE_PID" 2> /dev/null
  wait "$SERVE_PID" 2> /dev/null
  SERVE_PID=''
  save
}

# -- the two apps ---------------------------------------------------------------------------------------------------------------
# wait_for SECONDS COMMAND: whether COMMAND succeeds within that time. In a subshell: a signal taken meanwhile would
# otherwise run its trap with the output still turned away.
wait_for() {
  n=0
  until ( eval "$2" ) > /dev/null 2>&1; do
    [ "$n" -lt "$1" ] || return 1
    sleep 1; n=$((n + 1))
  done
}
# end_apps: ends the installed apps and the copies that this run started: those given this run's socket directory.
end_apps() {
  [ -n "$R" ] || return 0
  ours="(pledge-app --socket-dir|preserve-app --pledge-socket-dir) $R/run|$PAPP/Contents/MacOS/preserve-app\$"
  pids=$(pgrep -f "$ours" 2> /dev/null)
  [ -n "$pids" ] || return 0
  kill $pids 2> /dev/null
  wait_for 5 '! pgrep -f "$ours"' || kill -9 $pids 2> /dev/null
}
# dropped: how many lines of the serving pledge say that it dropped a connection to control.sock.
dropped() { grep -cF -- "$(w 42.dropped)" "$WORK/serve.out"; }

# -- the launch agent of pledge serve ---------------------------------------------------------------------------------------------
# job_wait SECONDS OLDPID: looks at the job (launchctl print into $WORK/job) until it runs under a process that is not OLDPID, for
# at most SECONDS; 0 if it does. launchd starts it at the load and starts it again after ThrottleInterval (10 seconds).
job_wait() {
  n=0
  while :; do
    launchctl print "gui/$(id -u)/$SERVE_ID" > "$WORK/job" 2>&1
    pid=$(sed -n 's/^[[:space:]]*pid = \([0-9][0-9]*\)$/\1/p' "$WORK/job" | head -n 1)
    if grep -q '^[[:space:]]*state = running$' "$WORK/job" && [ -n "$pid" ] && [ "$pid" != "${2:-}" ]; then return 0; fi
    [ "$n" -lt "$1" ] || return 1
    sleep 1; n=$((n + 1))
  done
}
# job_pid: the process the last command printed for the job, if it printed one.
job_pid() { sed -n 's/^[[:space:]]*pid = \([0-9][0-9]*\)$/\1/p' "$WORK/out" | head -n 1; }

# -- the steps -----------------------------------------------------------------------------------------------------------------
s_1() {
  begin 1
  run "$(w 1.run)"
  expect "$(w 1.status)"; expect "$(w 1.installer)"; expect "$(w 1.stamp)"
  grep -i notari "$WORK/out" > /dev/null && see "the notarization line: $(grep -i notari "$WORK/out" | head -n 1)" || see "no line about the notarization"
  [ "$DIFF" = 0 ] || stop "the package is not the signed one"
  finish
}
s_2() {
  begin 2
  run "$(w 2.run)"
  expect "$(w 2.accepted)"; expect "$(w 2.source)"
  [ "$DIFF" = 0 ] || stop "Gatekeeper does not accept the package"
  finish
}
s_3() {
  begin 3
  run "$(w 3.run)"
  expect_count 5 "$(w 3.none)"
  [ "$DIFF" = 0 ] || stop "something of an earlier installation is there: sudo sh $LIB/uninstall.sh first, or use another Mac"
  finish
}
s_4() {
  begin 4
  # /Applications is the system's: its mode, owner and group are the same after the installation as before it.
  run "$(w 4.applications)"
  before=$(awk '{ print $1, $3, $4 }' "$WORK/out")
  INSTALLED=1; save
  say "The installation asks for the password of sudo."
  run_tty "$(w 4.run)"
  expect "$(w 4.done)"
  must
  run "$(w 4.applications)"
  after=$(awk '{ print $1, $3, $4 }' "$WORK/out")
  [ "$after" = "$before" ] || differ "the installation changed /Applications: it was $before, it is $after"
  finish
}
s_5() {
  begin 5
  run_tty "$(w 5.run)"
  has "$(w 5.asking)" && has "$(w 5.automatic)" && has "$(w 5.serve)"; expect "$(w 5.preserve)" || see "the scripts' lines are not in the log: $(said)"
  finish
}
s_6() {
  begin 6
  run "$(w 6.run)"
  [ "$(grep -c '^[-d]' "$WORK/out")" = 11 ] || differ "expected eleven lines; it said: $(said)"
  awk -v owner="$(w 6.owner)" '$3 != owner || substr($1, 6, 1) == "w" || substr($1, 9, 1) == "w" { print "not root-only: " $0 }' "$WORK/out" > "$WORK/bad"
  [ ! -s "$WORK/bad" ] || { differ "$(head -n 1 "$WORK/bad")"; stop "a path the package put there, or a directory above it, is not root's alone"; }
  finish
}
s_7() {
  begin 7
  run "$(w 7.run)"
  expect_count 5 "$(w 7.valid)"; expect_count 5 "$(w 7.satisfies)"
  finish
}
s_8() {
  begin 8
  run "$(w 8.run)"
  expect "$(w 8.identifier)$HOLDER_ID"; expect "$(w 8.team)$TEAM"; expect "$(w 8.flags)"; expect "$(w 8.authority)"; expect "$(w 8.timestamp)"
  finish
}
s_9() {
  begin 9
  run "$(w 9.run)"
  expect "$(w 9.identifier)"; expect "TeamIdentifier=$TEAM"; expect "$(w 9.flags)"; expect "$(w 9.timestamp)"
  finish
}
s_10() {
  begin 10
  run "$(w 10.run)"
  expect "$(w 10.identifier)"; expect "TeamIdentifier=$TEAM"; expect "$(w 10.flags)"; expect "$(w 10.timestamp)"
  finish
}
s_11() {
  begin 11
  run "$(w 11.run)"
  expect "$(w 11.application)"; expect "$(w 11.groups)"; expect "$(w 11.team)"; expect "$TEAM.$HOLDER_ID"
  refuse_words "$(w 11.never)"
  finish
}
s_12() {
  begin 12
  # The page's line takes the path unquoted: a copy under a name without blanks.
  given=$HOLDER_PROFILE
  cp "$given" "$WORK/holder.provisionprofile" || stop "the profile cannot be copied: $given"
  HOLDER_PROFILE=$WORK/holder.provisionprofile
  say "\$HOLDER_PROFILE is a copy of $given"
  run "$(w 12.run)"
  HOLDER_PROFILE=$given
  expect_silent
  finish
}
# app_signature BUNDLE RUN IDENTIFIER: the installed app is root's alone and signed as a release's under IDENTIFIER.
app_signature() {
  run "$2"
  [ "$(grep -c '^[-d]' "$WORK/out")" = 4 ] || differ "expected the app at $1 with its list, its program and its icon; it said: $(said)"
  awk -v owner="$(w 39.owner)" '/^[-d]/ && ($3 != owner || substr($1, 6, 1) == "w" || substr($1, 9, 1) == "w") { print "not root-only: " $0 }' "$WORK/out" > "$WORK/bad"
  [ ! -s "$WORK/bad" ] || differ "$(head -n 1 "$WORK/bad")"
  expect "$(w 39.valid)"; expect "$(w 39.satisfies)"
  grep -qxF "$3" "$WORK/out" || differ "expected \"$3\"; it said: $(said)"
  expect "TeamIdentifier=$TEAM"; expect "$(w 39.flags)"; expect "$(w 39.authority)"; expect "$(w 39.timestamp)"
}
# no_entitlement RUN: the installed app carries none.
no_entitlement() {
  run "$1"
  [ "$RC" = 0 ] || differ "codesign cannot show the app's entitlements: $(said)"
  refuse_words "$(w 40.key)"; refuse_words "$(w 40.xml)"
}
s_39() { begin 39; app_signature "$APP" "$(w 39.run)" "$(w 39.identifier)"; finish; }
s_40() { begin 40; no_entitlement "$(w 40.run)"; finish; }
s_44() { begin 44; app_signature "$PAPP" "$(w 44.run)" "$(w 44.identifier)"; finish; }
s_45() { begin 45; no_entitlement "$(w 45.run)"; finish; }
service_state() {
  # $1 the step's number, $2 the role
  run "$(w 13.run | sed "s/asking/$2/")"
  if has "$(w 13.missing)"; then
    see "the service $2 is not loaded in this session: $(said)"
  else
    expect "$(w 13.program) $LIB/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"
    has "$(w 13.idle)" || see "the service $2 is not idle: $(grep -E 'state = ' "$WORK/out" | head -n 1)"
  fi
}
s_13() { begin 13; service_state 13 asking; finish; }
s_14() { begin 14; run "$(w 14.run)"; has "$(w 13.missing)" && see "the service automatic is not loaded in this session: $(said)" || { expect "$(w 13.program) $LIB/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"; has "$(w 13.idle)" || see "the service automatic is not idle"; }; finish; }
s_15() {
  begin 15
  job_wait "$HANG_GUARD" ''
  run "$(w 15.run)"
  if ! has "$(w 15.running)"; then
    differ "the launch agent of pledge serve does not run: $(said)"
    say "pledge serve processes: $(pgrep -fl 'pledge serve' | tr '\n' ' ')"
    # The job's own words go nowhere: the same program with the same defaults, for five seconds, says why.
    launchctl bootout "gui/$(id -u)/$SERVE_ID" > /dev/null 2>&1
    say "+ /usr/local/bin/pledge serve (five seconds, the defaults)"
    ( /usr/local/bin/pledge serve < /dev/null > "$WORK/why" 2>&1 & pid=$!; sleep 5; kill "$pid" 2> /dev/null; wait "$pid" 2> /dev/null )
    quote "$WORK/why"
    stop "pledge serve does not run as the launch agent; a pledge serve of a Terminal holds the same sockets: end it and run this again"
  fi
  expect "$(w 15.program)"
  grep -qE "^[[:space:]]+$(w 15.argument)\$" "$WORK/out" || differ "no argument $(w 15.argument) among its arguments: $(grep -A4 'arguments = ' "$WORK/out" | tr '\n' ' ')"
  JOB_PID=$(job_pid)
  [ -n "$JOB_PID" ] || stop "the job has no process id in what launchctl printed"
  finish
}
s_38() {
  begin 38
  run "$(w 38.run)"
  expect "$(w 38.running)"; expect "$(w 38.program)"; expect "$(w 38.socket)"
  grep -qE "^[[:space:]]+$(w 38.argument)\$" "$WORK/out" || differ "no argument $(w 38.argument) among its arguments: $(grep -A4 'arguments = ' "$WORK/out" | tr '\n' ' ')"
  finish
}
s_16() {
  begin 16
  run "$(w 16.run)"
  expect "$(w 16.agent)"; expect "$(w 16.control)"; expect "$(w 16.service)"
  dir=${TMPDIR:-/tmp}; dir=${dir%/}
  has "$dir/pledge/control.sock" || see "the sockets are not under this Terminal's TMPDIR ($dir/pledge): a pledge started here would not find this one: $(said)"
  finish
}
s_17() {
  begin 17
  run "$(w 17.run)"
  expect "$(w 17.asking)"; expect "$(w 17.automatic)"
  finish
}
s_18() {
  begin 18
  OLD_PID=$JOB_PID
  run "$(w 18.run)"
  expect_silent
  finish
}
s_19() {
  begin 19
  job_wait "$HANG_GUARD" "$OLD_PID" || differ "launchd did not start pledge serve again within $HANG_GUARD seconds"
  run "$(w 19.run)"
  expect "$(w 19.running)"
  JOB_PID=$(job_pid)
  { [ -n "$JOB_PID" ] && [ "$JOB_PID" != "$OLD_PID" ]; } || differ "pledge serve does not run under another process than before ($OLD_PID)"
  see "what the job says of its end: $(grep -E 'last exit|last terminating' "$WORK/out" | tr '\n' ' ')"
  finish
}
s_20() {
  begin 20
  run "$(w 20.run)"
  [ ! -s "$WORK/out" ] || differ "expected no output (not running any more); it said: $(said)"
  JOB_PID=''
  finish
}
s_21() {
  begin 21
  run "$(w 21.run)"
  expect "$(w 21.says) $TAG, built from $COMMIT12)"
  finish
}
s_22() {
  begin 22
  [ -n "$R" ] || stop "no state directory"
  serve_start
  has "$(w 22.directories)" || differ "no line \"$(w 22.directories)\""
  has "$(w 22.notice)" || differ "no line \"$(w 22.notice)\""
  has "$(w 22.serving)" || { differ "pledge did not serve: $(said)"; stop "pledge serve does not serve against the package's holder"; }
  finish
}
s_23() {
  begin 23
  run "$(w 23.run)"
  expect "$(w 23.asking)"; expect "$(w 23.automatic)"
  finish
}
s_24() {
  begin 24
  run "$(w 24.run)"
  expect "$(w 24.keys)"
  finish
}
s_25() {
  begin 25
  serve_stop
  run "sleep 2; $(w 25.run | sed 's/^kill \$SERVE_PID; //')"
  [ ! -s "$WORK/out" ] || see "a holder is still there two seconds after pledge ended: $(said)"
  finish
}
# refusing COMMAND WORDS [MORE]: the command writes config.json, and pledge serve must end at once with the words, and never
# serve.
refusing() {
  run "$1"
  expect "$2"
  [ -z "${3:-}" ] || expect "$3"
  refuse_words "$(w 22.serving)"
  [ "$RC" != 0 ] || differ "pledge serve ended with status 0"
}
s_26() { begin 26; refusing "$(w 26.run)" "$(w 26.names)" "$(w 26.cannot)"; finish; }
s_27() { begin 27; refusing "$(w 27.run)" "$(w 27.names)"; finish; }
s_28() { begin 28; refusing "$(w 28.run)" "$(w 28.names)"; finish; }
s_29() {
  begin 29
  run "$(w 29.run)"
  expect "$(w 29.notthere)"
  refuse_words "$(w 22.serving)"
  refuse_words "development form"
  see "the line pledge said: $(grep -F "$(w 29.notthere)" "$WORK/out" | head -n 1)"
  finish
}
s_30() {
  begin 30
  run "$(w 30.run)"
  expect_silent
  job_wait "$HANG_GUARD" '' || see "pledge serve is not running $HANG_GUARD seconds after its load: the removal ends it only if it runs"
  finish
}
s_31() {
  begin 31
  say "The removal asks for the password of sudo, if it asks again."
  run_tty "$(w 31.run)"
  expect "$(w 31.removed)"
  must
  INSTALLED=0; save
  finish
}
s_32() {
  begin 32
  run "$(w 32.run)"
  expect_count 10 "$(w 32.none)"
  finish
}
s_33() {
  begin 33
  run "$(w 33.run)"
  expect "$(w 33.gone)"
  finish
}
s_34() {
  begin 34
  run "$(w 34.run)"
  expect_count 2 "$(w 34.gone)"
  finish
}
s_35() {
  begin 35
  run "$(w 35.run)"
  [ ! -s "$WORK/out" ] || differ "a pledge serve is still running; it said: $(said)"
  finish
}
s_36() {
  begin 36
  run "$(w 36.run)"
  expect "$(w 36.none)"
  finish
}
s_37() {
  begin 37
  run "$(w 37.run)"
  must
  R=''; save
  finish
}

# What follows asks pledge, never the app: what it let in is in its record, what it dropped in a line on its standard error.
s_41() {
  begin 41
  APP_READY=0
  serve_start
  if ! has "$(w 22.serving)"; then differ "pledge did not serve: $(said)"; serve_stop; finish; return; fi
  # The line about control.sock comes after the one that says it serves.
  wait_for "$HANG_GUARD" 'grep -qF "$(w 41.rule)" "$WORK/serve.out"'
  cp "$WORK/serve.out" "$WORK/out"
  expect "$(w 41.rule) $TEAM may use it"
  run "$(w 41.run)"
  expect "$(w 41.blocked)"
  [ "$DIFF" != 0 ] || APP_READY=1
  finish
}
s_42() {
  begin 42
  if [ "$APP_READY" = 0 ]; then differ "not run: step 41 gave no release's pledge with a rule to act on"; finish; return; fi
  printf '\a'
  say "You are needed now: the installed pledge.app opens against the pledge of this run."
  printf 'Press return when you are at the Mac: '
  if ! read -r _; then differ "nobody answered at the terminal"; finish; return; fi
  run "$(w 42.run)"
  if [ "$RC" != 0 ] || ! wait_for "$HANG_GUARD" 'pgrep -f "$APP/Contents/MacOS/pledge-app --socket-dir $R/run"'; then
    differ "$APP does not run: $(said)"; end_apps; finish; return
  fi
  say "NOW: in pledge's app (no window: the key symbol in the menu bar, Open window) choose Programs, press Forget on"
  say "/usr/bin/example-one, and confirm the system's prompt, which names that. The script waits $PATIENCE seconds."
  wait_for "$PATIENCE" 'eval "$(w 42.read)" | grep -qF "$(w 42.forgotten)"'
  run "$(w 42.read)"
  expect "$(w 42.forgotten)"
  [ "$(dropped)" = 0 ] || differ "pledge dropped a connection: $(grep -F -- "$(w 42.dropped)" "$WORK/serve.out" | head -n 1)"
  end_apps
  finish
}
s_43() {
  begin 43
  if [ "$APP_READY" = 0 ]; then differ "not run: step 41 gave no release's pledge with a rule to act on"; serve_stop; finish; return; fi
  run "$(w 43.run)"
  expect "$(w 43.adhoc)"; expect "$(w 43.identifier)"
  if [ "$DIFF" = 0 ]; then
    before=$(dropped)
    say "+ $(w 43.start) &"
    # exec: the background process is the copy itself.
    ( eval "exec $(w 43.start)" ) < /dev/null > "$WORK/copy.out" 2>&1 &
    copy=$!
    if wait_for "$HANG_GUARD" '[ "$(dropped)" -gt "$before" ]'; then
      grep -F -- "$(w 42.dropped)" "$WORK/serve.out" | tail -n 1 > "$WORK/out"
      quote "$WORK/out"
      expect "$(w 43.dropped)"
    else
      differ "pledge did not say within $HANG_GUARD seconds that it dropped the copy; the copy said: $(tail -n 3 "$WORK/copy.out" | tr '\n' ' ')"
    fi
    end_apps
    wait "$copy" 2> /dev/null
  fi
  [ ! -e "$R/copy" ] || run "$(w 43.remove)"
  [ ! -e "$R/copy" ] || differ "the copy is still there: $R/copy"
  serve_stop
  finish
}

# preserve's app asks pledge only on its Setup pane, and only reads there: pledge writes down nothing of it. So the person
# says what the pane shows, and the script reads what pledge dropped.
s_46() {
  begin 46
  PAPP_READY=0
  serve_start
  if ! has "$(w 22.serving)"; then differ "pledge did not serve: $(said)"; serve_stop; finish; return; fi
  wait_for "$HANG_GUARD" 'grep -qF "$(w 41.rule)" "$WORK/serve.out"'
  cp "$WORK/serve.out" "$WORK/out"
  expect "$(w 41.rule) $TEAM may use it"
  if [ "$DIFF" != 0 ]; then finish; return; fi
  PAPP_READY=1
  printf '\a'
  say "You are needed now: the installed preserve.app opens against the pledge of this run, and against no preserve."
  printf 'Press return when you are at the Mac: '
  if ! read -r _; then differ "nobody answered at the terminal"; PAPP_READY=0; finish; return; fi
  run "$(w 46.run)"
  if [ "$RC" != 0 ] || ! wait_for "$HANG_GUARD" 'pgrep -f "$PAPP/Contents/MacOS/preserve-app --pledge-socket-dir $R/run"'; then
    differ "$PAPP does not run: $(said)"; PAPP_READY=0; end_apps; finish; return
  fi
  say "NOW: in preserve's app (no window: the drive symbol in the menu bar, Open window) choose Setup."
  say "Does it say at 1 \"$(w 46.answers)\" and at 2 \"$(w 46.nobackup)\"?"
  printf 'Type y if so, otherwise what you see, then return: '
  answer=''
  read -r answer || answer='(no answer)'
  printf 'answered: %s\n' "$answer" >> "$RECORD"
  [ "$answer" = y ] || differ "the Setup pane does not show that pledge answered: $answer"
  # A moment for pledge's line, where the answer came before it.
  wait_for 3 '[ "$(dropped)" -gt 0 ]'
  [ "$(dropped)" = 0 ] || differ "pledge dropped a connection: $(grep -F -- "$(w 42.dropped)" "$WORK/serve.out" | head -n 1)"
  end_apps
  finish
}
s_47() {
  begin 47
  if [ "$PAPP_READY" = 0 ]; then differ "not run: step 46 gave no release's pledge and no installed app"; serve_stop; finish; return; fi
  run "$(w 47.run)"
  expect "$(w 43.adhoc)"; expect "$(w 47.identifier)"
  if [ "$DIFF" = 0 ]; then
    before=$(dropped)
    say "+ $(w 47.start) &"
    # exec: the background process is the copy itself.
    ( eval "exec $(w 47.start)" ) < /dev/null > "$WORK/copy.out" 2>&1 &
    copy=$!
    say "NOW: a second preserve app has started, the copy. Choose Setup in its window (no window: the drive symbol in"
    say "the menu bar, Open window). The script waits $PATIENCE seconds."
    if wait_for "$PATIENCE" '[ "$(dropped)" -gt "$before" ]'; then
      grep -F -- "$(w 42.dropped)" "$WORK/serve.out" | tail -n 1 > "$WORK/out"
      quote "$WORK/out"
      expect "$(w 43.dropped)"
    else
      differ "pledge did not say within $PATIENCE seconds that it dropped the copy; the copy said: $(tail -n 3 "$WORK/copy.out" | tr '\n' ' ')"
    fi
    end_apps
    wait "$copy" 2> /dev/null
  fi
  [ ! -e "$R/copy" ] || run "$(w 43.remove)"
  [ ! -e "$R/copy" ] || differ "the copy is still there: $R/copy"
  serve_stop
  finish
}

# preserve's app as the package installs it: opened with no argument, so against the launch agent's preserve serve (step 38)
# and the person's own pledge, on a Mac that has no site bundle and no backup target. The app only reads. A window that is not
# drawn is what the person sees and nothing in a log, so the person says it; where it is not, the script takes a sample of the
# app and its log, for the one who reads it afterwards.
s_48() {
  begin 48
  socket="$HOME/Library/Application Support/p-reserve/p-reserve.sock"
  if [ ! -e "$socket" ]; then differ "no preserve serve of the package has made $socket: step 38 shows why"; finish; return; fi
  run "$(w 48.run)"
  if [ "$RC" != 0 ] || ! wait_for "$HANG_GUARD" 'pgrep -f "$PAPP/Contents/MacOS/preserve-app\$"'; then
    differ "$PAPP does not run: $(said)"; end_apps; finish; return
  fi
  printf '\a'
  say "You are needed now: the installed preserve.app is open, as for a person (no window: the drive symbol in the menu bar, Open window)."
  say "Does the window show a side bar with $(w 48.panes), and on its right a notice or a pane, and not an empty window?"
  printf 'Type y if so, otherwise what you see, then return: '
  answer=''
  read -r answer || answer='(no answer)'
  printf 'answered: %s\n' "$answer" >> "$RECORD"
  if [ "$answer" != y ]; then
    differ "the window of preserve's app is not drawn as it should be: $answer"
    if command -v sample > /dev/null 2>&1; then
      sample preserve-app 3 -file "$RECORDS/package-preserve-app-sample.txt" > /dev/null 2>&1 || true
      log show --last 2m --style compact --predicate 'process == "preserve-app"' > "$RECORDS/package-preserve-app-log.txt" 2>&1 || true
      say "a sample of the app and its log of the last two minutes: $RECORDS/package-preserve-app-sample.txt and $RECORDS/package-preserve-app-log.txt"
    fi
  fi
  end_apps
  finish
}

# -- the end ---------------------------------------------------------------------------------------------------------------------
summary() {
  say ""
  say "== result"
  say "part: $PHASE"
  say "package: $PKG"
  say "release: $TAG, commit $COMMIT12, team $TEAM"
  say "macOS: $(sw_vers -productVersion 2> /dev/null) ($(sw_vers -buildVersion 2> /dev/null))"
  quote "$WORK/verdicts"
  say "differences: $DIFFS"
  say "A dialog or prompt this script did not announce is not in the record: say so when you send it."
}

# undo: ends an app and a pledge this run started, takes the package away if this run installed it, removes the directory
# (a copy of the app's program lies in it).
undo() {
  STEP=undo
  end_apps
  [ -z "$SERVE_PID" ] || serve_stop
  # Only what this script installed: a package that was there before is the person's.
  if [ "$INSTALLED" = 1 ] && [ -e "$LIB/uninstall.sh" ]; then
    say "the package is installed: taking it away (sudo)"
    run_tty "sudo sh $LIB/uninstall.sh"
    [ "$RC" = 0 ] && INSTALLED=0 || say "it did not go: in Terminal, sudo sh $LIB/uninstall.sh"
  elif [ ! -e "$LIB" ]; then
    INSTALLED=0
  fi
  if [ -n "$R" ] && [ -d "$R" ]; then rm -rf "$R" && R=''; fi
  if [ "$INSTALLED" = 0 ] && [ -z "$R" ]; then rm -f "$STATE"; else save; fi
  STEP=''
}

abandon() {
  trap '' HUP INT TERM
  STARTED=0
  rest=''
  for step in $STEPS; do
    case "$RAN" in *" $step "*) ;; *) rest="$rest $step" ;; esac
  done
  undo
  summary
  say "STOPPED: $1"
  say "NOT DONE (steps):${rest:- nothing}"
  leave 1
}

interrupted() { trap '' HUP INT TERM; stop "interrupted${STEP:+ in step $STEP}"; }
at_exit() { if [ "$STARTED" = 1 ]; then stop "the script ended by itself, which is its fault"; fi; rm -rf "$WORK"; }

if [ "$MODE" = undo ]; then
  say "== undo"
  if [ -f "$STATE" ]; then . "$STATE"; else say "no earlier run left a state file"; fi
  undo
  if [ -e "$LIB" ] || [ -e "/Library/LaunchAgents/$HOLDER_ID.asking.plist" ] || [ -e "/Library/LaunchAgents/$SERVE_ID.plist" ] \
    || [ -e "/Library/LaunchAgents/$PRESERVE_SERVE_ID.plist" ] || [ -e "$APP" ] || [ -e "$PAPP" ]; then
    say "still there: $LIB, the property lists, $APP or $PAPP. This script takes away only what it installed; in Terminal: sudo sh $LIB/uninstall.sh"
    leave 1
  fi
  say "nothing of the package is left"
  leave 0
fi

trap at_exit EXIT
trap interrupted HUP INT TERM
{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "part: $PHASE"
  echo "commit of this checkout: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null)"
  echo "release tag $TAG: $(git -C "$ROOT" rev-parse "refs/tags/$TAG^{commit}" 2> /dev/null)"
  echo "package: $PKG"
  echo "team: $TEAM; the key holder's profile: $HOLDER_PROFILE"
  echo "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"
} | while IFS= read -r line; do say "$line"; done
case "$PHASE" in
  all|checks|app|preserve-app)
    R=$(mktemp -d /tmp/pledge-package.XXXXXX) || stop "cannot make the state directory"
    mkdir -p "$R/state" "$R/run" && chmod 700 "$R" "$R/state" "$R/run" || stop "cannot make $R/state and $R/run" ;;
esac
export PKG HOLDER_PROFILE TEAM TAG COMMIT12 HOLDER_ID SERVE_ID PRESERVE_SERVE_ID LIB APP PAPP R
STARTED=1
save
for n in $STEPS; do
  # A step that ends the run through stop never comes back.
  "s_$n"
done
STARTED=0
# Nothing left to take away: the next run starts anew.
if [ "$INSTALLED" = 0 ] && [ -z "$R" ]; then rm -f "$STATE"; fi
summary
case "$PHASE" in
  install) say "the package stays installed; next: sh hand-test/package-run.sh --phase checks" ;;
  checks|app|preserve-app) say "the package stays installed; to take it away: sh hand-test/package-run.sh --phase remove" ;;
esac
if [ "$DIFFS" = 0 ]; then say "every step as expected, or to see"; leave 0; fi
leave 1
