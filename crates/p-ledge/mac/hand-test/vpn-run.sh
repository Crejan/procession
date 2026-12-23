#!/bin/sh
# The operator's hand test of the VPN profiles on a Mac as one run: the hand checks M1 to M8 of
# ../../adr/vpn-profiles-on-a-mac.md, with a site that has a VPN and a person of two segments, and one record of it.
# ../../doc/vpn-on-a-mac.md says what each step runs and shows. The commands and the expected words are listed below,
# and --check-pages holds each to the row of its step. It runs against the state directory and the socket directory of
# its own, never the person's. The operator's, on a Mac, in a terminal of the logged-in session (not over ssh), with the
# package of a release installed, from the root of the checkout that is on that release's commit:
#   sh crates/p-ledge/mac/hand-test/vpn-run.sh
#   sh crates/p-ledge/mac/hand-test/vpn-run.sh --renewal 60     (M6 too: wait up to 60 minutes for the renewal)
#   sh crates/p-ledge/mac/hand-test/vpn-run.sh --app             (pledge's installed app takes the certificate and retires the key: steps 37 to 39 in the place of 12 and 31)
#   sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo
#   sh crates/p-ledge/mac/hand-test/vpn-run.sh --check-pages     (on any machine; runs nothing of the test)
# It takes no value: the release is the tag release-* on the checkout's commit, the bundle the file *.pledge in Downloads,
# a second bundle there for the same person the one for M5, whom they are for what they say, the two segments those the
# certificate names, and the signer's files *.vpn the new ones in Downloads. Where there are several of one, one question
# asks for its number. --tag, --bundle and --bundle2 name them for a test and for a script that calls this one.
# Unlike the setup test this one sends the enrolment file to the site: the person is enrolled for real, with a VPN
# certificate that the administrator revokes after the run. The one-time codes are typed at the terminal when pledge
# asks for them; they are no argument. The questions of a setup are asked in pledge's window (steps 9 and 23): the script
# says first what to look at, asks one thing at a time while the window is up, and only then says what to press
# (../../../../ci/hand-test/README.md); pledge itself closes that window after 60 seconds. Exit code: 0 every step as
# expected or to see, or the undo or the check is done; 1 a step differed, the run stopped, something is left, or the page
# and this script differ; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
MAC=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$MAC/../../.." && pwd -P) || exit 2
PAGE=$MAC/../doc/vpn-on-a-mac.md
PEM=hand-test/chain-pem.pl
. "$HERE/found.sh" || exit 2
. "$HERE/setup-parts.sh" || exit 2

HOLDER_ID=de.c-it-work.procession.pledge.holder
LIB=/usr/local/libexec/pledge
KEYCHAIN=$HOME/Library/Keychains/login.keychain-db
# The steps in the order of the page. Steps 37 to 39 are for --app: pledge's installed app starts at 37 and takes the certificate
# at 38, in the place of 12, and retires the key at 39, in the place of 31.
PLAN_PAGE="1 2 3 4 5 6 7 8 9 10 11 37 38 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 39 31 32 33 34 35 36"
PLAN="1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36"
PLAN_APP="1 2 3 4 5 6 7 8 9 10 11 37 38 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 39 32 33 34 35 36"
BLOCK_HEADING='## The values and the state directory'

# What a step runs and what it expects: the step, a dot and a name. Each stands in backquotes in the row of that step on the
# page. $PERSON, $SITE, $SEGA, $SEGB, $FILE, $FILE2 and $R in what a step expects are put in by the script.
words() {
  cat <<'WORDS'
1.run $PLEDGE --version
1.says (release
1.from built from
2.run codesign --verify --strict --verbose=2 $PLEDGE
2.valid valid on disk
2.satisfies satisfies its Designated Requirement
3.run launchctl print gui/$(id -u)/$HOLDER_ID.asking
3.program program =
3.missing Could not find service
4.run launchctl print gui/$(id -u)/$HOLDER_ID.automatic
5.run cp $BUNDLE $R/bundle.pledge; chmod 600 $R/bundle.pledge
5.run2 mkdir $R/second; chmod 700 $R/second; cp $BUNDLE2 $R/second/bundle.pledge; chmod 600 $R/second/bundle.pledge
6.run $PLEDGE serve --state-dir $R/state --socket-dir $R/run
6.directories pledge: use these directories with every command:
6.notice pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.
6.serving pledge: serving. SSH agent socket:
7.run security find-identity
7.list profiles list
8.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
8.person person: not set
9.run env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/bundle.pledge --state-dir $R/state --socket-dir $R/run
9.code One-time code (it is not shown):
9.terminal Allow? [y/N]
9.title set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection, and the VPN key
9.backup , and preserve's backup key
9.labels site, person, broker, TLS root, approvals CA, SSH CA, VPN client CA
9.lines , preserve's backup key logs in as, backup host key
9.holder set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection
9.button Go on to the touch
9.decline Decline
9.done pledge is set up for $PERSON at the site $SITE.
9.send Send this file to the administrator: $R/$PERSON-$SITE.enrolment
9.mcp To register pact with Claude Code, run:
10.run ls -l $R/$PERSON-$SITE.enrolment
10.mode -rw-------
11.run mkdir $R/in; chmod 700 $R/in; cp $FILE $R/in/$PERSON-$SITE.vpn; chmod 600 $R/in/$PERSON-$SITE.vpn
37.run open -n /Applications/pledge.app --args --socket-dir $R/run
37.waiting Waiting for the VPN certificate from an administrator.
37.button Take certificate file...
38.button Take certificate file...
38.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
38.profile vpn: $SITE: profile written
38.trust security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q
38.keep cp $R/state/vpn/tls-root.pem $R/tls-root.pem
12.run $PLEDGE vpn take $R/in/$PERSON-$SITE.vpn --state-dir $R/state --socket-dir $R/run
12.profiles profile: written
12.identity identity: $PERSON@
12.waits waits in System Settings
12.untrusted trusted: no
12.trusted trusted: yes
12.keep cp $R/state/vpn/tls-root.pem $R/tls-root.pem
13.run ls -l $R/state/vpn/$SITE.mobileconfig
13.mode -rw-------
13.lint plutil -lint $R/state/vpn/$SITE.mobileconfig
13.ok : OK
14.run plutil -extract PayloadIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig
14.identifier pledge.vpn.$SITE
14.first plutil -extract PayloadContent.1.IKEv2.LocalIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig
14.second plutil -extract PayloadContent.2.IKEv2.LocalIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig
14.remote1 plutil -extract PayloadContent.1.IKEv2.RemoteIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig
14.remote2 plutil -extract PayloadContent.2.IKEv2.RemoteIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig
14.address1 plutil -extract PayloadContent.1.IKEv2.RemoteAddress raw -o - $R/state/vpn/$SITE.mobileconfig
14.address2 plutil -extract PayloadContent.2.IKEv2.RemoteAddress raw -o - $R/state/vpn/$SITE.mobileconfig
14.identity plutil -extract PayloadContent.0.PayloadUUID raw -o - $R/state/vpn/$SITE.mobileconfig
14.cert1 plutil -extract PayloadContent.1.IKEv2.PayloadCertificateUUID raw -o - $R/state/vpn/$SITE.mobileconfig
14.cert2 plutil -extract PayloadContent.2.IKEv2.PayloadCertificateUUID raw -o - $R/state/vpn/$SITE.mobileconfig
14.group plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.DiffieHellmanGroup raw -o - $R/state/vpn/$SITE.mobileconfig
14.childgroup plutil -extract PayloadContent.1.IKEv2.ChildSecurityAssociationParameters.DiffieHellmanGroup raw -o - $R/state/vpn/$SITE.mobileconfig
14.cipher plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.EncryptionAlgorithm raw -o - $R/state/vpn/$SITE.mobileconfig
14.pq plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.PostQuantumKeyExchangeMethods raw -o - $R/state/vpn/$SITE.mobileconfig
14.pqfirst plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.PostQuantumKeyExchangeMethods.0 raw -o - $R/state/vpn/$SITE.mobileconfig
14.childpq plutil -extract PayloadContent.1.IKEv2.ChildSecurityAssociationParameters.PostQuantumKeyExchangeMethods raw -o - $R/state/vpn/$SITE.mobileconfig
14.fallback plutil -extract PayloadContent.1.IKEv2.AllowPostQuantumKeyExchangeFallback raw -o - $R/state/vpn/$SITE.mobileconfig
15.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
15.vpn vpn: $SITE: profile written
15.renewal vpn: renewal at
16.run security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q
17.run profiles list
17.run2 security find-identity
18.run ifconfig
19.run $PLEDGE vpn profile --state-dir $R/state --socket-dir $R/run
19.untrusted not trusted yet
20.run security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q
21.run ifconfig
22.run ifconfig
23.run env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/second/bundle.pledge --state-dir $R/state --socket-dir $R/run
23.title name the four existing keys of $PERSON to the site $SITE again: confirmed, automatic, delegation and connection; none is made; the VPN request is over the VPN key there is
23.labels site, person, broker, TLS root, approvals CA, SSH CA, VPN client CA, confirmed key, automatic key, delegation key, connection key
23.lines , preserve's backup key logs in as, backup host key, backup key
23.holder name the four existing keys of $PERSON to the site $SITE again: confirmed, automatic, delegation and connection; none is made
23.done already, and the request names the four keys there are.
23.send Send this file to the administrator, who enrols you again: $R/second/$PERSON-$SITE.enrolment
24.run mkdir $R/in2; chmod 700 $R/in2; cp $FILE2 $R/in2/$PERSON-$SITE.vpn; chmod 600 $R/in2/$PERSON-$SITE.vpn
24.take $PLEDGE vpn take $R/in2/$PERSON-$SITE.vpn --state-dir $R/state --socket-dir $R/run
24.profiles profile: written
24.identity identity: $PERSON@$SEGA.
24.count plutil -extract PayloadContent raw -o - $R/state/vpn/$SITE.mobileconfig
25.run profiles list
25.run2 security find-identity
25.connect ifconfig
26.held perl $PEM $R/state/vpn/certificate.json > $R/held.pem
26.heldprint openssl x509 -in $R/held.pem -noout -fingerprint -sha1
26.run $PLEDGE status --state-dir $R/state --socket-dir $R/run
26.waits renewed, and waits for you to install it
27.pem perl $PEM $R/state/vpn/certificate.json > $R/renewed.pem
27.print openssl x509 -in $R/renewed.pem -noout -fingerprint -sha1
27.delete security delete-certificate -Z $OLDHASH $KEYCHAIN
27.import security import $R/renewed.pem -k $KEYCHAIN
27.connect ifconfig
28.run security export -k $KEYCHAIN -t identities -f pkcs12 -P deny-everything -o $R/export.p12
28.clear rm -f $R/export.p12
29.run security find-identity
29.run2 profiles list
29.drop security delete-identity -Z $NEWHASH $KEYCHAIN
30.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
30.retire $PLEDGE keys retire $FINGERPRINT --state-dir $R/state --socket-dir $R/run
30.question retire the key
39.button Retire VPN key...
39.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
39.question retire the VPN key for the site $SITE (it is deleted)
31.run $PLEDGE keys retire vpn --state-dir $R/state --socket-dir $R/run
31.question retire the VPN key for the site $SITE (it is deleted)
31.deleted the VPN key is deleted
31.settings in System Settings
32.run $PLEDGE keys list --state-dir $R/state --socket-dir $R/run
33.run ls -A $R/state/vpn
33.none No such file or directory
34.run security remove-trusted-cert $R/tls-root.pem
34.hash openssl x509 -in $R/tls-root.pem -noout -fingerprint -sha1
34.delete security delete-certificate -Z $ROOTHASH $KEYCHAIN
35.run sleep 2; pgrep -fl pledge-key-holder
36.run rm -r $R
WORDS
}

# w NAME: the words of NAME. A name this script uses and does not list is its fault.
w() {
  words | awk -v id="$1" '$1 == id { sub(/^[^ ]+ /, ""); print; found = 1 } END { exit !found }' && return
  echo "vpn-run.sh: no words are listed as $1" >&2
  kill -TERM $$
}
# wv NAME: the same, with this run's values put in.
wv() {
  w "$1" | sed -e "s|[\$]PERSON|${PERSON:-}|g" -e "s|[\$]SITE|${SITE:-}|g" -e "s|[\$]SEGA|${SEGA:-}|g" -e "s|[\$]SEGB|${SEGB:-}|g" \
    -e "s|[\$]FILE2|${FILE2:-}|g" -e "s|[\$]FILE|${FILE:-}|g" -e "s|[\$]R/|${R:-}/|g" -e "s|[\$]R\$|${R:-}|"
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
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/vpn-check.XXXXXX") || exit 2
  : > "$tmp/bad"
  on_page=$(rows | sed -E 's/^\| ([0-9]+) \|.*/\1/' | tr '\n' ' ')
  [ "$on_page" = "$PLAN_PAGE " ] || printf '%s\n' "the steps of $PAGE are: $on_page" "the script runs: $PLAN_PAGE" >> "$tmp/bad"
  for step in $PLAN_PAGE; do
    grep -q "^s_$step()" "$HERE/vpn-run.sh" || echo "the script has no step s_$step" >> "$tmp/bad"
  done
  words | awk '{ name = $1; sub(/^[^ ]+ /, ""); print name "\t" $0 }' > "$tmp/words"
  cut -f 1 "$tmp/words" | sort | uniq -d | sed 's/^/listed twice: /' >> "$tmp/bad"
  tab=$(printf '\t')
  while IFS=$tab read -r name text; do
    step=${name%%.*}
    rows | grep -E "^\| $step \|" | grep -qF -e "\`$text\`" \
      || echo "$name: the row of step $step has no \`$text\`" >> "$tmp/bad"
    grep -qE "wv? $name([^A-Za-z0-9]|\$)" "$HERE/vpn-run.sh" || echo "$name: listed and not used" >> "$tmp/bad"
  done < "$tmp/words"
  grep -oE 'wv? [0-9]+\.[a-z0-9]+' "$HERE/vpn-run.sh" | cut -d ' ' -f 2 | sort -u > "$tmp/used"
  while read -r name; do
    cut -f 1 "$tmp/words" | grep -qxF "$name" || echo "$name: used and not listed" >> "$tmp/bad"
  done < "$tmp/used"
  [ -n "$(block "$PAGE" "$BLOCK_HEADING")" ] || echo "no sh block under \"$BLOCK_HEADING\"" >> "$tmp/bad"
  [ -f "$HERE/chain-pem.pl" ] || echo "no hand-test/chain-pem.pl" >> "$tmp/bad"
  { [ "$(w 9.button)" = "$GO_ON" ] && [ "$(w 9.decline)" = "$DECLINE" ]; } \
    || echo "setup-parts.sh says other words of the window's buttons than this script lists" >> "$tmp/bad"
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
usage, from the root of the checkout:
  sh crates/p-ledge/mac/hand-test/vpn-run.sh [--renewal MINUTES]
      sets pledge up from the site bundle in Downloads, has the administrator enrol the person, takes the VPN certificate,
      and runs the hand checks M1 to M8 of the VPN profiles record with the profile pledge writes; then retires it all.
      The one-time codes are typed at the terminal when pledge asks for them; they are no argument. With a second bundle
      for the same person in Downloads M5 is run. --renewal keeps pledge serve until it renews the certificate, for at
      most that many minutes (M6): the site's certificate must be so short that the renewal falls due within that time
  sh crates/p-ledge/mac/hand-test/vpn-run.sh --app
      the same run, with pledge's installed app (/Applications/pledge.app) shown the VPN row, taking the certificate file
      and retiring the key in the place of the command line (steps 37 to 39 for 12 and 31)
  sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo
      retires what an earlier run left, and says what is still there
  sh crates/p-ledge/mac/hand-test/vpn-run.sh --check-pages
      compares the script with its page and runs nothing else
  For a test and for a script that calls this one; without them they are found:
  --bundle FILE    the site bundle
  --bundle2 FILE   the second bundle for the same person and site, for M5
  --tag TAG        the release the installed package is of, a tag of this checkout
  --pledge PATH    the pledge to run; /usr/local/bin/pledge, the package's, if not given (also for --undo)
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run BUNDLE_AT='' BUNDLE2_AT='' PERSON='' SITE='' SEGA='' SEGB='' TAG='' BROKER='' VPN=0 BACKUP=0 RENEWAL=0 APP=0
PLEDGE=/usr/local/bin/pledge ANY_OS=0 COMMIT12='' DOMAIN=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundle) [ "$#" -ge 2 ] || refuse "--bundle needs the bundle's path"; BUNDLE_AT=$2; shift 2 ;;
    --bundle2) [ "$#" -ge 2 ] || refuse "--bundle2 needs the bundle's path"; BUNDLE2_AT=$2; shift 2 ;;
    --tag) [ "$#" -ge 2 ] || refuse "--tag needs the release's tag"; TAG=$2; shift 2 ;;
    --renewal) [ "$#" -ge 2 ] || refuse "--renewal needs the minutes"; RENEWAL=$2; shift 2 ;;
    --pledge) [ "$#" -ge 2 ] || refuse "--pledge needs a path"; PLEDGE=$2; shift 2 ;;
    --app) APP=1; PLAN=$PLAN_APP; shift ;;
    --undo) MODE=undo; shift ;;
    --check-pages) check_page ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done

if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
cd "$MAC" || refuse "cannot enter $MAC"
RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/vpn.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
# Where the answers are typed: the terminal. Only a test of this script gives another.
TTY=${VPN_RUN_TTY:-/dev/tty}

# second_bundle: BUNDLE2_AT, where --bundle2 did not name one: another bundle in Downloads for the same person and site.
second_bundle() {
  [ -z "$BUNDLE2_AT" ] || return 0
  for file in "$HOME"/Downloads/*.pledge; do
    [ -f "$file" ] && [ "$(bundle_for "$file")" = "$PERSON $SITE" ] && ! cmp -s "$file" "$BUNDLE_AT" && printf '%s\n' "$file"
  done > "$FOUND/others"
  [ -s "$FOUND/others" ] || return 0
  pick "$FOUND/others" "other bundles for $PERSON at the site $SITE in Downloads (the second one, for M5)" || refuse "no second bundle was chosen"
  BUNDLE2_AT=$PICKED
}

FOUND=$(mktemp -d "${TMPDIR:-/tmp}/vpn-found.XXXXXX") || refuse "cannot make a temporary directory"
trap 'rm -rf "${FOUND:?}"' EXIT
if [ "$MODE" = run ]; then
  [ ! -e "$STATE" ] || refuse "$STATE is there: an earlier run left something; sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo"
  for tool in git codesign launchctl pgrep pkill mktemp awk sed grep find tee stty cmp security profiles ifconfig plutil openssl perl; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
  perl -MJSON::PP -MMIME::Base64 -MDigest::SHA -e 1 2> /dev/null || refuse "perl lacks JSON::PP, MIME::Base64 or Digest::SHA"
  [ -f "$PEM" ] || refuse "no $MAC/$PEM"
  ( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal for the one-time codes: run it in Terminal"
  case "$PLEDGE" in /*) ;; *) refuse "--pledge takes an absolute path" ;; esac
  case "$PLEDGE" in *[!A-Za-z0-9._/@+-]*) refuse "--pledge may hold letters, digits and . _ / @ + - only" ;; esac
  [ -f "$PLEDGE" ] && [ -x "$PLEDGE" ] || refuse "$PLEDGE is no program: the package of the release is not installed"
  printf '%s\n' "$RENEWAL" | grep -qx '[0-9][0-9]*' || refuse "--renewal is a number of minutes"
  if [ "$APP" = 1 ]; then
    command -v open > /dev/null 2>&1 || refuse "open is not installed"
    [ -d /Applications/pledge.app ] || refuse "/Applications/pledge.app is not installed: the package of the release installs it"
    ! pgrep -f 'pledge.app/Contents/MacOS/pledge-app' > /dev/null 2>&1 || refuse "pledge's app is running: quit it first (the key symbol in the menu bar, Quit)"
  fi
  # setup registers pact with Claude Code where it finds `claude`; this run must not touch that.
  [ -z "$(PATH=/usr/bin:/bin:/usr/sbin:/sbin command -v claude 2> /dev/null)" ] || refuse "a claude is on the path this run gives pledge setup: it would register pact with it"
  the_release
  the_bundle
  [ "$VPN" = 1 ] || refuse "the bundle $BUNDLE_AT has no VPN"
  DOMAIN=$(fact "$FOUND/facts" vpn_domain)
  second_bundle
  if [ -n "$BUNDLE2_AT" ]; then
    [ "$(bundle_for "$BUNDLE2_AT")" = "$PERSON $SITE" ] || refuse "$BUNDLE2_AT is no bundle for $PERSON at the site $SITE"
    cp "$FOUND/one" "$FOUND/facts2"
  fi
fi

RECORD=$RECORDS/vpn-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/vpn-run.XXXXXX") || refuse "cannot make a temporary directory"
: > "$WORK/verdicts"
BUNDLE='' BUNDLE2=''
if [ "$MODE" = run ]; then
  # The page's lines take the paths unquoted: copies under names without blanks.
  BUNDLE=$WORK/given.pledge
  cp "$BUNDLE_AT" "$BUNDLE" || refuse "cannot copy $BUNDLE_AT"
  cp "$FOUND/facts" "$WORK/facts"
  if [ -n "$BUNDLE2_AT" ]; then
    BUNDLE2=$WORK/given2.pledge
    cp "$BUNDLE2_AT" "$BUNDLE2" || refuse "cannot copy $BUNDLE2_AT"
    cp "$FOUND/facts2" "$WORK/facts2"
  fi
fi
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
exec 3< "$TTY" || refuse "cannot read $TTY"
rm -rf "${FOUND:?}"
trap - EXIT
# What the terminal's modes were: pledge turns the echo off for the code, and a pledge that is ended does not turn it on.
TTYMODES=$(stty -g < "$TTY" 2> /dev/null || true)

STARTED=0 STEP='' RAN=' ' RC=0 DIFF=0 DIFFS=0 R='' SERVING=0 SHOWN=0 FINGERPRINT='' RETIRED=0 LEFT=0 WINDOW='' GONE=0 WRONG=0
FILE='' FILE2='' IDS0=0 TRUSTED=0 TRUST_ADDED=0 INSTALLED=0 ANSWER='' OLDHASH='' NEWHASH='' ROOTHASH='' M6=0

say() { printf '%s\n' "$*" >> "$RECORD"; printf '%s\n' "$*"; }
quote() { sed 's/^/  | /' "$1" | tee -a "$RECORD"; }

# The last line is the record's path.
leave() {
  trap - EXIT
  [ -z "$TTYMODES" ] || stty "$TTYMODES" < "$TTY" 2> /dev/null
  rm -rf "$WORK"
  say "the record, to send back:"
  say "$RECORD"
  exit "$1"
}

save() {
  {
    printf "R='%s'\nPLEDGE='%s'\nPERSON='%s'\nSITE='%s'\nSEGA='%s'\nSEGB='%s'\n" "$R" "$PLEDGE" "$PERSON" "$SITE" "$SEGA" "$SEGB"
    printf "IDS0='%s'\nTRUST_ADDED='%s'\n" "$IDS0" "$TRUST_ADDED"
  } > "$STATE"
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
# expect_entries N NAME: N lines of pledge history are the event NAME (a line is: time, #seq, event, the name).
expect_entries() {
  found=$(awk -v t="$2" '$3 == "event" && $4 == t' "$WORK/out" | wc -l | tr -d ' ')
  [ "$found" = "$1" ] || differ "expected $1 entries of type $2, found $found"
}
# must: the last command has to have succeeded, since nothing after it could run.
must() { [ "$RC" = 0 ] || stop "step $STEP failed (exit $RC): $(said)"; }

# -- the person --------------------------------------------------------------------------------------------------------------
# put TEXT: the text, and the person's answer to it in ANSWER, in the record. What was typed before is dropped.
put() {
  say "$1"
  drop_typed
  ANSWER=''
  read -r ANSWER <&3 || stop "no answer can be read from the terminal"
  printf 'answer: %s\n' "$ANSWER" >> "$RECORD"
}
ready() { put "$* Press return to go on."; }
# was TEXT: the person says whether it was so; anything else than y is what they saw instead.
was() {
  put "Was it so: $* Type y, or what you saw instead:"
  [ "$ANSWER" = y ] || differ "not \"$*\" but: $ANSWER"
}
# tell TEXT: nothing is expected; the answer is kept.
tell() {
  put "To see: $* Type what you saw:"
  see "$* $ANSWER"
}
# vpn_file REQUEST: the signer's file for REQUEST, once the person has put it into Downloads: PICKED is the one there that is
# newer than the request, else the one the person names. Fails where the administrator has no file today: an empty answer,
# the word none, no answer at all, or a second answer that is no file. A first answer that is no file is asked again once.
vpn_file() {
  say "Where the administrator cannot enrol you today: press return at the next prompt and answer none at the one after it. The run then ends and takes away what it made."
  ready "Save the file $PERSON-$SITE.vpn that the administrator gives you into Downloads."
  find "$HOME/Downloads" -maxdepth 1 -type f -name "$PERSON-$SITE*.vpn" -newer "$1" > "$WORK/vpnfiles" 2> /dev/null
  drop_typed
  if [ -s "$WORK/vpnfiles" ] && pick "$WORK/vpnfiles" "new files $PERSON-$SITE.vpn in Downloads" <&3; then return 0; fi
  say "No new file $PERSON-$SITE*.vpn is in Downloads."
  tries=0
  while [ "$tries" -lt 2 ]; do
    printf 'Type its full path, or drag the file here, then return. Where the administrator has no file today, type none, or just press return: ' >&2
    typed=''
    read -r typed <&3 || typed=''
    printf 'answer: %s\n' "$typed" >> "$RECORD"
    # Terminal puts a backslash before a blank of a dragged file's path, and a blank behind it.
    PICKED=$(printf '%s' "$typed" | sed -e 's/\\\(.\)/\1/g' -e 's/ *$//')
    case "$PICKED" in ''|none) PICKED=''; return 1 ;; esac
    [ ! -f "$PICKED" ] || return 0
    tries=$((tries + 1))
    [ "$tries" -ge 2 ] || say "$typed is no file."
  done
  PICKED=''
  return 1
}
# no_file_today STEP: the run ends here, through stop: its undo runs, and nothing is left at the site where nothing was sent.
no_file_today() {
  stop "step $1: the administrator has no file to hand over today, so the run cannot go on; run it again where the administrator can enrol you"
}

# ids: the number of identities in the login keychain, from what `security find-identity` printed in $WORK/out.
ids() { grep -cE '^ +[0-9]+\) [0-9A-F]{40} ' "$WORK/out"; }
# The person switches a service on and off in System Settings, VPN; this script never starts, stops or asks one through
# scutil, whose list holds no service of a configuration profile on macOS 27.3. A tunnel is what shows a service up: an
# interface ipsecN with an IPv4 address (the one an operator read there on 2026-12-22 was ipsec0 with an address of the
# site's pool). Waits count their pauses of 2 seconds.
UP_WAIT=120 DOWN_WAIT=60 REFUSE_WAIT=10
TUNNEL='' WHY=''
# tunnel COMMAND: of what COMMAND (ifconfig) prints, a line "ipsecN ADDRESS" for each such interface; the rest is not kept.
tunnel() {
  ( eval "$1" ) < /dev/null 2> /dev/null | awk '
    /^[^ \t]/ { name = $1; sub(/:$/, "", name); next }
    name ~ /^ipsec[0-9]+$/ && $1 == "inet" && $2 !~ /^169[.]254[.]/ { print name, $2 }'
}
shown() { printf '%s' "$TUNNEL" | tr '\n' ' ' | sed 's/ $//'; }
# wait_tunnel COMMAND up|down SECONDS: until a tunnel is there (up) or none is (down); TUNNEL holds the last reading.
wait_tunnel() {
  polls=0
  while :; do
    TUNNEL=$(tunnel "$1")
    case "$2" in up) [ -z "$TUNNEL" ] || return 0 ;; *) [ -n "$TUNNEL" ] || return 0 ;; esac
    [ "$polls" -lt "$(($3 / 2))" ] || return 1
    sleep 2
    polls=$((polls + 1))
  done
}
# tunnel_clear COMMAND: a tunnel up now is somebody's own: the person switches it off before the next reading means anything.
tunnel_clear() {
  TUNNEL=$(tunnel "$1")
  [ -n "$TUNNEL" ] || return 0
  say "A tunnel is up already ($(shown)). Switch that VPN off in System Settings, VPN; waiting up to $DOWN_WAIT seconds."
  wait_tunnel "$1" down "$DOWN_WAIT" || { WHY="a tunnel was up before ($(shown)) and stayed"; return 1; }
}
# dial COMMAND SEGMENT: the person switches the service on; CONNECTED is 1 where a tunnel comes up within UP_WAIT seconds.
dial() {
  CONNECTED=0 WHY=''
  tunnel_clear "$1" || return 0
  say "In System Settings, VPN, switch on the service \"$SITE $2\". Waiting up to $UP_WAIT seconds for a tunnel with an address ($1)."
  if wait_tunnel "$1" up "$UP_WAIT"; then
    CONNECTED=1
    say "tunnel: $(shown)"
  else
    WHY="no tunnel came up in $UP_WAIT seconds"
  fi
}
# undial COMMAND SEGMENT: the person switches the service off again.
undial() {
  say "Switch the service \"$SITE $2\" off again in System Settings, VPN. Waiting up to $DOWN_WAIT seconds for the tunnel to end."
  wait_tunnel "$1" down "$DOWN_WAIT" || differ "the tunnel is still up after $DOWN_WAIT seconds ($(shown)): switch it off"
}

# profile_here COMMAND: whether the profile pledge writes for the site is installed, by COMMAND (profiles list): 0 yes, 1 no,
# 2 it cannot be read. Only the lines that name the identifier are kept in the record, none of the person's other profiles.
profile_here() {
  id=$(wv 14.identifier)
  say "+ $1 (the lines that name $id are kept)"
  ( eval "$1" ) < /dev/null > "$WORK/profiles" 2>&1
  prc=$?
  if [ "$prc" != 0 ]; then say "(exit $prc) it said: $(head -n 3 "$WORK/profiles" | tr '\n' ' ')"; return 2; fi
  pattern=$(printf '%s' "$id" | sed 's/[.]/\\./g')
  grep -E "(^|[^A-Za-z0-9._-])$pattern([^A-Za-z0-9_-]|\$)" "$WORK/profiles" > "$WORK/mine" || true
  [ -s "$WORK/mine" ] || { say "(exit 0) no line names $id"; return 1; }
  quote "$WORK/mine"
}

# serving: pledge serve, up to the line that it serves.
serving() {
  serve_start "$(w 6.run)" || return 1
  await "$WORK/serve.out" "$(w 6.serving)" "$HANG_GUARD" "$WORK/serve.rc"
}

# own_fingerprints: of what pledge keys list printed in $WORK/out, the fingerprints of the keys that are pledge's own.
# The key holder lists every key of its group, the person's own pledge's among them, and those are marked not-own: this
# run never touches one.
own_fingerprints() {
  awk '/^(shared|bound|confirmed|automatic|delegation|connection) / { fp = $2; next }
       /^        / && fp != "" { if ($0 !~ /not-own/) print fp; fp = "" }' "$WORK/out"
}

# retire_own_keys: retires each key that pledge made in this run's state directory, one by one; RETIRED counts them.
# The key holder asks the person itself, with a prompt that names the key.
retire_own_keys() {
  RETIRED=0
  count=0
  while [ "$count" -lt 12 ]; do
    count=$((count + 1))
    run "$(w 30.run)"
    FINGERPRINT=$(own_fingerprints | head -n 1)
    [ -n "$FINGERPRINT" ] || return 0
    say "The Mac asks for your touch or password; the prompt names: $(w 30.question) $FINGERPRINT (it is deleted)"
    say "Give it only if it names that."
    beside /dev/null "$(w 30.retire)"
    ended 120 "keys retire .*--state-dir $R/state "
    if [ "$RC" = 0 ]; then
      RETIRED=$((RETIRED + 1))
    else
      differ "the key $FINGERPRINT was not retired: $(said)"
      LEFT=1
      return 1
    fi
  done
  differ "more keys than any setup makes"
  LEFT=1
}
# retire_vpn_key: retires the VPN key where there is one.
retire_vpn_key() {
  [ -e "$R/state/vpn/key.pk8" ] || return 0
  say "The Mac asks for your touch or password; the prompt names: $(wv 31.question)"
  say "Give it only if it names that."
  beside /dev/null "$(w 31.run)"
  ended 120 "keys retire vpn .*--state-dir $R/state "
  if [ "$RC" != 0 ]; then
    differ "the VPN key was not retired: $(said)"
    LEFT=1
    return 1
  fi
}

# thumb: the SHA-1 fingerprint openssl printed in $WORK/out, as security wants it (40 hex digits, no colons).
thumb() { sed -e 's/^.*=//' -e 's/://g' "$WORK/out" | head -n 1; }

# -- the steps -----------------------------------------------------------------------------------------------------------------
s_1() {
  begin 1
  run "$(w 1.run)"
  expect "$(w 1.says) $TAG, $(w 1.from) $COMMIT12)"
  [ "$DIFF" = 0 ] || stop "this pledge is not the release $TAG: the package of that release is to be installed"
  finish
}
s_2() {
  begin 2
  run "$(w 2.run)"
  expect "$(w 2.valid)"; expect "$(w 2.satisfies)"
  [ "$DIFF" = 0 ] || stop "this pledge is not the signed one"
  finish
}
# service ROLE: the launch agent of the package for the person, loaded and pointing at the holder inside the bundle.
service() {
  if has "$(w 3.missing)"; then
    differ "the service $1 is not loaded in this session: $(said)"
    stop "the package's services are not loaded: log out and in again, or bootstrap the two property lists of the package, then run again"
  fi
  expect "$(w 3.program) $LIB/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"
}
s_3() { begin 3; run "$(w 3.run)"; service asking; finish; }
s_4() { begin 4; run "$(w 4.run)"; service automatic; finish; }
s_5() {
  begin 5
  run "$(wv 5.run)"
  expect_silent
  must
  cmp -s "$BUNDLE" "$R/bundle.pledge" || differ "the copy is not the bundle"
  if [ -n "$BUNDLE2" ]; then
    run "$(wv 5.run2)"
    expect_silent
    must
  else
    see "no second bundle: M5 is not run"
  fi
  finish
}
s_6() {
  begin 6
  if ! serving; then
    sleep 1
    serve_show
    see "pledge's words: $(grep '^pledge' "$WORK/serve.out" | tail -n 1)"
    stop "pledge serve ended or does not say that it serves"
  fi
  sleep 1
  serve_show
  cp "$WORK/serve.out" "$WORK/out"
  expect "$(w 6.directories)"; expect "$(w 6.notice)"
  finish
}
s_7() {
  begin 7
  run "$(w 7.run)"
  must
  IDS0=$(ids)
  see "the login keychain holds $IDS0 identities before the run; the later steps count from here"
  # Installing a profile of this identifier replaces the person's own: nothing is taken or opened before this is read.
  profile_here "$(w 7.list)"
  case $? in
    0) differ "a profile $(wv 14.identifier) is installed already"
       stop "remove the profile $SITE VPN in System Settings first: this run would replace it" ;;
    2) differ "the installed profiles cannot be read"
       stop "profiles list cannot be read, so it is not known whether this run would replace the person's own profile of the site" ;;
  esac
  save
  finish
}
s_8() {
  begin 8
  run "$(w 8.run)"
  expect "$(w 8.person)"
  finish
}
s_9() {
  begin 9
  title=$(wv 9.title)
  labels=$(w 9.labels)
  if [ "$BACKUP" = 1 ]; then title="$title$(w 9.backup)"; labels="$labels$(w 9.lines)"; fi
  say "The bundle is for $PERSON at the site $SITE, broker $BROKER. If that is not whom you meant, press $(w 9.decline) in the window."
  setup_question "$(wv 9.run)" "setup $R/bundle.pledge" "$BUNDLE_AT" "$title" "$labels" "$(wv 9.holder)"
  ! grep -qF -- "$(w 9.terminal)" "$WORK/serve.out" || differ "pledge serve asked on its terminal, not in its window"
  [ "$RC" = 0 ] || { differ "pledge setup ended with status $RC: $(said)"; stop "the setup did not go as the bundle says"; }
  expect "$(w 9.code)"; expect "$(wv 9.done)"; expect "$(wv 9.send)"; expect "$(w 9.mcp)"
  refuse_words "Registering pact with Claude Code"
  asked_after "Did the Mac ask for your touch or password after you pressed $(w 9.button)?"
  anchors "$WORK/facts"
  [ "$DIFF" = 0 ] || stop "the setup did not go as the bundle says"
  finish
}
s_10() {
  begin 10
  run "$(wv 10.run)"
  expect "$(w 10.mode)"
  finish
}
s_11() {
  begin 11
  say "The file $R/$PERSON-$SITE.enrolment is the person's request. This run SENDS it: the administrator enrols the person"
  say "for two segments, as the site's documentation says (fundament: doc/network.md, \"A person's VPN"
  say "certificate at enrolment\"), and gives you the file $PERSON-$SITE.vpn the signer made. It holds no secret."
  vpn_file "$R/$PERSON-$SITE.enrolment" || no_file_today 11
  say "the signer's file: $PICKED"
  FILE=$WORK/given.vpn
  cp "$PICKED" "$FILE" || stop "cannot copy $PICKED"
  run "$(wv 11.run)"
  expect_silent
  must
  save
  finish
}
s_12() {
  begin 12
  say "macOS may now ask for your login password, to trust the site's root for the VPN (IPsec) only."
  say "Cancel that dialog: M3 shows that the server is refused before that trust is given. Allow it only if you cannot cancel,"
  say "and the run says so."
  run "$(wv 12.run)"
  [ "$RC" = 0 ] || differ "exit $RC, not 0; it said: $(said)"
  expect "$(w 12.profiles)"; expect "$(w 12.waits)"
  # The segments are those the certificate names: A stays at M5, B is the one left out.
  suffix=$(printf '%s' "$DOMAIN" | sed 's/[.]/\\&/g')
  segments=$(sed -n "s/^$(wv 12.identity)\([a-z0-9-]*\)\.$suffix\$/\1/p" "$WORK/out")
  if [ "$(printf '%s\n' "$segments" | grep -c .)" = 2 ]; then
    SEGA=$(printf '%s\n' "$segments" | sed -n 1p)
    SEGB=$(printf '%s\n' "$segments" | sed -n 2p)
    see "the certificate's segments: $SEGA and $SEGB"
  else
    differ "the certificate does not name two identities $PERSON@SEGMENT.$DOMAIN: $(said)"
  fi
  serve_show
  [ "$DIFF" = 0 ] || stop "the certificate was not taken or no profile was written"
  if has "$(w 12.trusted)"; then
    TRUSTED=1
    put "The site's root is trusted for the VPN already. Did you allow a dialog of macOS just now? Type y, or n if no dialog came (the root was trusted before this run):"
    if [ "$ANSWER" = y ]; then TRUST_ADDED=1; see "the root was trusted by this run's allowed dialog: M3's refusal before the trust is not shown"
    else see "the site's root was trusted for IPsec before this run: M3's refusal before the trust is not shown"; fi
  else
    expect "$(w 12.untrusted)"
  fi
  if [ -f "$R/state/vpn/tls-root.pem" ]; then
    run "$(wv 12.keep)"
    must
  fi
  save
  finish
}
s_13() {
  begin 13
  run "$(wv 13.run)"
  expect "$(w 13.mode)"
  run "$(wv 13.lint)"
  expect "$(w 13.ok)"
  finish
}
s_14() {
  begin 14
  run "$(wv 14.run)"
  expect "$(wv 14.identifier)"
  run "$(wv 14.first)"; one=$(head -n 1 "$WORK/out")
  run "$(wv 14.second)"; two=$(head -n 1 "$WORK/out")
  case "$one,$two" in
    "$PERSON@$SEGA."*",$PERSON@$SEGB."*|"$PERSON@$SEGB."*",$PERSON@$SEGA."*) see "the local identifiers: $one and $two" ;;
    *) differ "the local identifiers are not $PERSON@$SEGA.* and $PERSON@$SEGB.* : $one and $two" ;;
  esac
  run "$(wv 14.remote1)"; r1=$(head -n 1 "$WORK/out")
  run "$(wv 14.remote2)"; r2=$(head -n 1 "$WORK/out")
  [ "$r1" = "$r2" ] && [ -n "$r1" ] || differ "the two services have another remote identifier: $r1 and $r2"
  run "$(wv 14.address1)"; a1=$(head -n 1 "$WORK/out")
  run "$(wv 14.address2)"; a2=$(head -n 1 "$WORK/out")
  [ "$a1" = "$a2" ] && [ -n "$a1" ] || differ "the two services dial another server: $a1 and $a2"
  see "one server: $a1, remote identifier $r1: the gateway must be reached under that name"
  run "$(wv 14.identity)"; i0=$(head -n 1 "$WORK/out")
  run "$(wv 14.cert1)"; c1=$(head -n 1 "$WORK/out")
  run "$(wv 14.cert2)"; c2=$(head -n 1 "$WORK/out")
  [ -n "$i0" ] && [ "$i0" = "$c1" ] && [ "$i0" = "$c2" ] || differ "the two services do not name the one identity of the profile: $i0, $c1, $c2"
  # The key exchange the profile asks for (adr/vpn-key-exchange-hybrid-post-quantum.md): X25519 and AES-256-GCM always;
  # ML-KEM-768 and no fallback only where the bundle says hybrid and this Mac is macOS 26 or later.
  run "$(wv 14.group)"; [ "$(head -n 1 "$WORK/out")" = 31 ] || differ "the IKE group is not 31 (X25519): $(said)"
  run "$(wv 14.childgroup)"; [ "$(head -n 1 "$WORK/out")" = 31 ] || differ "the child group is not 31 (X25519): $(said)"
  run "$(wv 14.cipher)"; [ "$(head -n 1 "$WORK/out")" = AES-256-GCM ] || differ "the IKE cipher is not AES-256-GCM: $(said)"
  run "$(wv 14.childpq)"; [ "$RC" != 0 ] || differ "the child SAs name a post-quantum key exchange: the IKE SA's covers them"
  KX=$(fact "$WORK/facts" vpn_key_exchange)
  MACOS=$(sw_vers -productVersion 2> /dev/null | cut -d . -f 1)
  case "$MACOS" in ''|*[!0-9]*) MACOS=0 ;; esac
  if [ "${KX:-}" = hybrid ] && [ "${MACOS:-0}" -ge 26 ]; then
    see "the bundle says hybrid and this Mac is macOS $MACOS: the profile names ML-KEM-768 and no fallback"
    run "$(wv 14.pqfirst)"; [ "$(head -n 1 "$WORK/out")" = 36 ] || differ "the IKE SA's first additional key exchange is not 36 (ML-KEM-768): $(said)"
    run "$(wv 14.fallback)"; [ "$(head -n 1 "$WORK/out")" = 0 ] || differ "the fallback to the classical exchange is not 0: $(said)"
  else
    see "the bundle says ${KX:-classical} on macOS $MACOS: the profile names no post-quantum key exchange"
    run "$(wv 14.pq)"; [ "$RC" != 0 ] || differ "the profile names a post-quantum key exchange where it should not"
    run "$(wv 14.fallback)"; [ "$RC" != 0 ] || differ "the profile names a fallback where it names no post-quantum key exchange"
  fi
  finish
}
s_15() {
  begin 15
  run "$(w 15.run)"
  expect "$(wv 15.vpn)"; expect "$(w 15.renewal)"
  expect "$PERSON@$SEGA."; expect "$PERSON@$SEGB."
  finish
}
s_16() {
  begin 16
  if [ "$TRUSTED" = 1 ]; then
    see "the root was trusted when the profile was written: nothing to show of the refusal"
  else
    run "$(w 16.run)"
    [ "$RC" != 0 ] || differ "macOS trusts the site's root for IPsec before pledge gave the trust"
  fi
  finish
}
s_17() {
  begin 17
  say "System Settings lists the profile $SITE VPN (pledge opened it). Install it there. The profile shows as not verified:"
  say "that is expected. Watch for one thing while you install it: whether you are asked for a password. If you are, answer it."
  ready "Install the profile $SITE VPN in System Settings now."
  was "the installation asked for no password."
  tell "which panes of System Settings you went through to find the profile."
  profile_here "$(w 17.run)" || differ "profiles list does not list $(wv 14.identifier)"
  was "System Settings, VPN, lists the services \"$SITE $SEGA\" and \"$SITE $SEGB\"."
  run "$(w 17.run2)"
  now=$(ids)
  [ "$now" = $((IDS0 + 1)) ] || differ "the login keychain holds $now identities, expected $((IDS0 + 1)): one identity for the key"
  INSTALLED=1
  finish
}
s_18() {
  begin 18
  if [ "$TRUSTED" = 1 ]; then
    see "the root was trusted already: the refusal is not shown"
  else
    if tunnel_clear "$(w 18.run)"; then
      say "In System Settings, VPN, switch on the service \"$SITE $SEGA\". It is expected to fail: the site's root is not trusted for the VPN yet."
      ready "Switch it on now, and go on once System Settings shows that it failed."
      if wait_tunnel "$(w 18.run)" up "$REFUSE_WAIT"; then differ "a tunnel came up ($(shown)) while the root was not trusted for the VPN"; fi
      tell "what System Settings says of the refused connection."
      undial "$(w 18.run)" "$SEGA"
    else
      differ "the refusal was not read: $WHY"
    fi
  fi
  finish
}
s_19() {
  begin 19
  if [ "$TRUSTED" = 1 ]; then
    see "the root was trusted already: nothing to give"
  else
    say "macOS asks for your login password to trust the site's root for the VPN (IPsec): this time allow it."
    run "$(w 19.run)"
    must
    refuse_words "$(w 19.untrusted)"
  fi
  finish
}
s_20() {
  begin 20
  if [ "$TRUSTED" = 1 ]; then
    run "$(w 20.run)"
    [ "$RC" = 0 ] || differ "macOS does not trust the root for IPsec: $(said)"
  else
    run "$(w 20.run)"
    if [ "$RC" = 0 ]; then TRUST_ADDED=1; save; else differ "macOS does not trust the root for IPsec after pledge vpn profile: $(said)"; fi
  fi
  finish
}
# gateway SEGMENT: what the gateway shows of the session that is up: the person reads it there.
gateway() {
  say "On the gateway, as the site's model has it: a Linux host with strongSwan: swanctl --list-sas, and the log of charon"
  say "(journalctl -u strongswan); the appliance: VPN, IPsec, Status Overview, and its IPsec log."
  put "Type the remote identity the gateway shows for this session:"
  case "$ANSWER" in *"$PERSON@$1."*) say "as expected: the identity of the segment $1" ;; *) differ "the gateway shows \"$ANSWER\", expected the identity $PERSON@$1.<the VPN domain>" ;; esac
  tell "the name of the connection the gateway put this session on (swanctl: the line before ESTABLISHED; the appliance: IKEv2 and a segment)."
  put "Type the algorithms the gateway shows for this session's IKE SA (swanctl: the line with the encryption, the PRF and the key exchange):"
  case "$ANSWER" in *AES_GCM_16_256*PRF_HMAC_SHA2_256*CURVE_25519*|*AES_GCM_16_256*CURVE_25519*PRF_HMAC_SHA2_256*) say "as expected: AES-GCM-256, SHA2-256 as the PRF, X25519" ;; *) differ "the gateway shows \"$ANSWER\", expected AES_GCM_16_256, PRF_HMAC_SHA2_256 and CURVE_25519 (M4)" ;; esac
  if [ "${KX:-}" = hybrid ] && [ "${MACOS:-0}" -ge 26 ]; then
    tell "whether the gateway names ML_KEM_768 as the additional key exchange of the IKE SA (V2): it does where its responder takes ML-KEM. Where it does not, the service must not have connected."
  fi
}
# connect COMMAND SEGMENT: the person switches the service of the segment on; where a tunnel comes up it asks what the gateway shows.
connect() {
  dial "$1" "$2"
  if [ "$CONNECTED" = 1 ]; then
    say "as expected: connected"
    gateway "$2"
  else
    differ "the service $SITE $2 is not connected: $WHY"
    see "the gateway's log of the refused session: the proposals it holds and macOS sent"
  fi
  undial "$1" "$2"
}
s_21() { begin 21; connect "$(w 21.run)" "$SEGA"; finish; }
s_22() { begin 22; connect "$(w 22.run)" "$SEGB"; finish; }
s_23() {
  begin 23
  if [ -z "$BUNDLE2" ]; then
    see "no second bundle: M5 is not run"
  else
    labels=$(w 23.labels)
    [ -z "$(fact "$WORK/facts2" backup_login)" ] || labels="$labels$(w 23.lines)"
    setup_question "$(wv 23.run)" "setup $R/second/bundle.pledge" "$BUNDLE2_AT" "$(wv 23.title)" "$labels" "$(wv 23.holder)"
    ! grep -qF -- "$(w 9.terminal)" "$WORK/serve.out" || differ "pledge serve asked on its terminal, not in its window"
    [ "$RC" = 0 ] || { differ "pledge setup again ended with status $RC: $(said)"; stop "the setup again did not go as the bundle says"; }
    expect "$(w 9.code)"; expect "$(w 23.done)"; expect "$(wv 23.send)"
    asked_after "Did the Mac ask for your touch or password after you pressed $(w 9.button)?"
    [ "$DIFF" = 0 ] || stop "the setup again did not go as the bundle says"
  fi
  finish
}
s_24() {
  begin 24
  if [ -z "$BUNDLE2" ]; then
    see "no second bundle: M5 is not run"
  else
    say "Now the site's part of M5: remove $PERSON from the members of the segment $SEGB, then the administrator enrols the file"
    say "$R/second/$PERSON-$SITE.enrolment and gives you the file $PERSON-$SITE.vpn the signer made: it names $SEGA alone."
    vpn_file "$R/second/$PERSON-$SITE.enrolment" || no_file_today 24
    say "the signer's second file: $PICKED"
    FILE2=$WORK/given2.vpn
    cp "$PICKED" "$FILE2" || stop "cannot copy $PICKED"
    run "$(wv 24.run)"
    expect_silent
    must
    run "$(wv 24.take)"
    [ "$RC" = 0 ] || differ "exit $RC, not 0; it said: $(said)"
    expect "$(w 24.profiles)"; expect "$(wv 24.identity)"
    refuse_words "$PERSON@$SEGB."
    serve_show
    [ "$DIFF" = 0 ] || stop "the second certificate was not taken or no profile was written for it"
    run "$(wv 24.count)"
    [ "$(head -n 1 "$WORK/out")" = 2 ] || differ "the profile does not hold the identity and one service: $(said)"
    save
  fi
  finish
}
s_25() {
  begin 25
  if [ -z "$BUNDLE2" ]; then
    see "no second bundle: M5 is not run"
  else
    ready "Install the new profile $SITE VPN in System Settings now: it replaces the earlier one."
    profile_here "$(w 25.run)" || differ "profiles list does not list $(wv 14.identifier)"
    was "System Settings, VPN, lists the service \"$SITE $SEGA\" and no service of $SEGB."
    run "$(w 25.run2)"
    now=$(ids)
    [ "$now" = $((IDS0 + 1)) ] || differ "the login keychain holds $now identities, expected $((IDS0 + 1)): one identity for the key"
    dial "$(w 25.connect)" "$SEGA"
    if [ "$CONNECTED" = 1 ]; then say "as expected: the service of $SEGA connects"; else differ "the service $SITE $SEGA is not connected: $WHY"; fi
    undial "$(w 25.connect)" "$SEGA"
  fi
  finish
}
s_26() {
  begin 26
  if [ "$RENEWAL" = 0 ]; then
    see "no --renewal: M6 is not run"
  else
    # What pledge holds, as a certificate file, before it renews: the one the profile in System Settings is for.
    run "$(w 26.held)"
    must
    run "$(w 26.heldprint)"
    must
    OLDHASH=$(thumb)
    say "pledge serve renews at two thirds of the certificate's life; waiting up to $RENEWAL minutes for it."
    waited=0
    while [ "$waited" -lt "$((RENEWAL * 2))" ]; do
      run "$(w 26.run)"
      if has "$(w 26.waits)"; then M6=1; break; fi
      sleep 30
      waited=$((waited + 1))
    done
    if [ "$M6" = 1 ]; then
      serve_show
      say "as expected: pledge renewed the certificate and the new profile waits"
    else
      differ "no renewal within $RENEWAL minutes: M6 is not shown; the certificate must live so short that the renewal falls due"
    fi
  fi
  finish
}
s_27() {
  begin 27
  if [ "$M6" = 0 ]; then
    see "M6 is not run"
  else
    say "M6 asks whether the renewed certificate, added to the login keychain alone and with no new profile, is enough."
    say "The profile in System Settings is NOT replaced. To make the answer mean something the old certificate is taken out of"
    say "the keychain first (the key stays): the services then have only the renewed certificate beside the key."
    run "$(w 27.pem)"
    must
    run "$(w 27.print)"
    must
    NEWHASH=$(thumb)
    if [ -n "$OLDHASH" ] && [ "$OLDHASH" != "$NEWHASH" ]; then
      run "$(w 27.delete)"
      say "(the old certificate is out of the keychain if this exited 0)"
      run "$(w 27.import)"
      see "importing the renewed certificate alone: $(said)"
      dial "$(w 27.connect)" "$SEGA"
      if [ "$CONNECTED" = 1 ]; then see "RECORDED FOR LATER: the service connects with the renewed certificate alone: the profile need not be written after a renewal"
      else see "RECORDED FOR LATER: the service does not connect with the renewed certificate alone: the profile must be written after a renewal: $WHY"; fi
      undial "$(w 27.connect)" "$SEGA"
    else
      differ "the renewed certificate is the old one: nothing to compare"
    fi
  fi
  finish
}
s_28() {
  begin 28
  say "M8: a program of its own (security) exports the identity from the login keychain."
  say "The command exports every identity of the keychain it is let to; the file it writes is deleted at once."
  say "Watch for two things: 1 whether a keychain prompt comes before the command ends, 2 which key it names."
  say "DENY every prompt: nothing is to leave the keychain."
  ready "The command runs when you go on."
  run "$(w 28.run)"
  if [ -s "$R/export.p12" ]; then see "the export wrote a file, exit $RC"; else see "the export wrote no file, exit $RC"; fi
  run "$(w 28.clear)"
  was "a keychain prompt came before the command ended."
  was "you denied every prompt."
  tell "which key the prompt named."
  finish
}
s_29() {
  begin 29
  say "M7: remove the profile $SITE VPN in System Settings (where you installed it)."
  ready "Remove the profile $SITE VPN there now."
  INSTALLED=0
  run "$(w 29.run)"
  now=$(ids)
  if [ "$M6" = 1 ] && [ "$now" = $((IDS0 + 1)) ]; then
    see "the identity added by M6's import is still in the keychain: it is taken out below"
    if [ -n "$NEWHASH" ]; then run "$(w 29.drop)"; fi
    run "$(w 29.run)"
    now=$(ids)
  fi
  [ "$now" = "$IDS0" ] || differ "the login keychain holds $now identities, expected $IDS0: the profile's removal left an identity"
  profile_here "$(w 29.run2)"
  case $? in
    0) differ "profiles list still lists $(wv 14.identifier): the profile is not removed" ;;
    2) differ "profiles list cannot be read: whether the profile is removed is not shown" ;;
  esac
  finish
}
s_30() {
  begin 30
  retire_own_keys
  [ "$RETIRED" = $((4 + BACKUP)) ] || differ "expected $((4 + BACKUP)) keys retired, there were $RETIRED"
  [ "$LEFT" = 0 ] || stop "a key of this run was not retired"
  finish
}
s_31() {
  begin 31
  retire_vpn_key
  [ "$LEFT" = 0 ] || stop "the VPN key was not retired"
  expect "$(w 31.deleted)"; expect "$(w 31.settings)"
  say "The certificate stays good at the gateway until it ends or the site revokes it: tell the administrator to revoke it."
  finish
}
s_32() {
  begin 32
  run "$(w 32.run)"
  [ -z "$(own_fingerprints)" ] || differ "keys of this run are left: $(own_fingerprints | tr '\n' ' ')"
  refuse_words "vpn     "
  [ "$DIFF" = 0 ] || stop "a key of this run is left: the directory stays until it is retired"
  finish
}
s_33() {
  begin 33
  run "$(w 33.run)"
  left=$(grep -v -F "$(w 33.none)" "$WORK/out" | grep -v '^$' | head -n 1)
  [ -z "$left" ] || differ "something of the VPN key is left: $left"
  [ "$DIFF" = 0 ] || stop "the VPN key is left: the directory stays until it is retired"
  finish
}
# distrust: takes away the trust for IPsec this run gave, and the root certificate it put into the keychain.
distrust() {
  [ "$TRUST_ADDED" = 1 ] && [ -f "$R/tls-root.pem" ] || return 0
  run "$(wv 34.run)"
  [ "$RC" = 0 ] || { differ "the trust for IPsec is still given: $(said)"; LEFT=1; return 1; }
  run "$(w 34.hash)"
  ROOTHASH=$(thumb)
  if [ -n "$ROOTHASH" ]; then
    run "$(w 34.delete)"
    [ "$RC" = 0 ] || see "the root certificate of the site is still in the login keychain (Keychain Access, login): $(said)"
  fi
  TRUST_ADDED=0
}
s_34() {
  begin 34
  if [ "$TRUST_ADDED" = 1 ]; then
    distrust
    [ "$LEFT" = 0 ] || stop "the trust for the VPN is left: sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo"
  else
    see "this run gave no trust: nothing to take away"
  fi
  finish
}
# Any key holder of the account, the package's included: the step only shows it, and ends none (the page says so).
s_35() {
  begin 35
  serve_stop
  run "$(w 35.run)"
  [ ! -s "$WORK/out" ] || see "a holder is still there two seconds after pledge ended: $(said)"
  finish
}
s_36() {
  begin 36
  run "$(w 36.run)"
  must
  R=''; rm -f "$STATE"
  finish
}

# end_app: ends pledge's app of this run, the one that was given this run's socket directory.
end_app() { [ -z "${R:-}" ] || pkill -f "pledge-app --socket-dir $R/run" 2> /dev/null || true; }

# The steps of --app (pledge's installed app, which a release's pledge lets in), in the place of steps 12 and 31.
s_37() {
  begin 37
  say "pledge's installed app is started against this run's pledge, not the person's own: --socket-dir $R/run."
  run "$(wv 37.run)"
  must
  sleep 3
  pgrep -f "pledge-app --socket-dir $R/run" > /dev/null 2>&1 || stop "pledge's app does not run: a release's pledge lets in only the app signed for it"
  ready "In the app open the window (the key symbol in the menu bar, Open window) and choose Keys."
  was "the row VPN says \"$(w 37.waiting)\" and has a button \"$(w 37.button)\"."
  finish
}
s_38() {
  begin 38
  say "macOS may now ask for your login password, to trust the site's root for the VPN (IPsec) only."
  say "Cancel that dialog: M3 shows that the server is refused before that trust is given. Allow it only if you cannot cancel,"
  say "and the run says so. While it is open the row says that pledge is asked: the window is not held."
  say "In the app press \"$(w 38.button)\" and choose the file $R/in/$PERSON-$SITE.vpn (in the open panel: Command-Shift-G, type the path, return, Open)."
  ready "Do that now, and wait until the row says Certificate until a date."
  run "$(wv 38.run)"
  [ "$RC" = 0 ] || stop "pledge status failed (exit $RC): $(said)"
  expect "$(wv 38.profile)"
  # The segments are those the certificate names: A stays at M5, B is the one left out.
  suffix=$(printf '%s' "$DOMAIN" | sed 's/[.]/\\&/g')
  names=$(grep -F -- "$(wv 38.profile)" "$WORK/out" | head -n 1 | sed -e 's/^.* from [^ ]*: //' -e 's/;.*//')
  segments=$(printf '%s\n' "$names" | tr ',' '\n' | sed -e 's/^ *//' -e "s/^$PERSON@\\([a-z0-9-]*\\)\\.$suffix\$/\\1/" | grep -v '[@ ]' || true)
  if [ "$(printf '%s\n' "$segments" | grep -c .)" = 2 ]; then
    SEGA=$(printf '%s\n' "$segments" | sed -n 1p)
    SEGB=$(printf '%s\n' "$segments" | sed -n 2p)
    see "the certificate's segments: $SEGA and $SEGB"
  else
    differ "the certificate does not name two identities $PERSON@SEGMENT.$DOMAIN: $(said)"
  fi
  serve_show
  [ "$DIFF" = 0 ] || stop "the certificate was not taken or no profile was written"
  run "$(w 38.trust)"
  if [ "$RC" = 0 ]; then
    TRUSTED=1
    put "The site's root is trusted for the VPN already. Did you allow a dialog of macOS just now? Type y, or n if no dialog came (the root was trusted before this run):"
    if [ "$ANSWER" = y ]; then TRUST_ADDED=1; see "the root was trusted by this run's allowed dialog: M3's refusal before the trust is not shown"
    else see "the site's root was trusted for IPsec before this run: M3's refusal before the trust is not shown"; fi
  fi
  if [ -f "$R/state/vpn/tls-root.pem" ]; then
    run "$(wv 38.keep)"
    must
  fi
  save
  was "the row VPN says Certificate until a date and that the profile is written, its button is \"Open profile\", and no word of pledge's own sentences (a path, a command) stands in it."
  finish
}
s_39() {
  begin 39
  say "The Mac asks for your touch or password; the prompt names: $(wv 39.question)"
  say "Give it only if it names that. In the app: the menu More on the row VPN, \"$(w 39.button)\", and Retire in the alert that comes first."
  ready "Do that now, and give the prompt."
  waited=0
  while [ -e "$R/state/vpn/key.pk8" ] && [ "$waited" -lt 120 ]; do sleep 1; waited=$((waited + 1)); done
  if [ -e "$R/state/vpn/key.pk8" ]; then
    differ "the VPN key is still there: the app's retirement did not end it"
    LEFT=1
    stop "the VPN key was not retired"
  fi
  run "$(w 39.run)"
  refuse_words "vpn     "
  was "the row VPN now says that the key is retired, that the profile \"$SITE VPN\" is removed in System Settings, and to ask an administrator for a new setup."
  end_app
  say "The certificate stays good at the gateway until it ends or the site revokes it: tell the administrator to revoke it."
  finish
}

# -- the end ---------------------------------------------------------------------------------------------------------------------
summary() {
  say ""
  say "== result"
  say "bundle for: $PERSON at the site $SITE, segments ${SEGA:-not taken} and ${SEGB:-not taken}"
  say "release: $TAG, commit $COMMIT12"
  say "macOS: $(sw_vers -productVersion 2> /dev/null) ($(sw_vers -buildVersion 2> /dev/null))"
  quote "$WORK/verdicts"
  say "differences: $DIFFS"
  if [ -n "$FILE" ]; then
    say "The enrolment file was sent to the administrator: the certificate it got stays good until it ends. Tell the administrator to revoke it."
  else
    say "No enrolment file was handed to the administrator: nothing is left at the site."
  fi
  say "A dialog or prompt this script did not announce is not in the record: say so when you send it."
}

# undo: retires every key this run's pledge made, takes away what it gave, ends its pledge serve, and removes the directory.
undo() {
  STEP=undo
  LEFT=0
  end_app
  if [ -n "$R" ] && [ -d "$R/state" ]; then
    serve_end
    if [ -s "$R/state/own-keys.json" ] || [ -e "$R/state/vpn/key.pk8" ]; then
      say "keys are left: pledge serve is started against the state directory of the run to retire them"
      if serving; then
        sleep 1
        serve_show
        retire_own_keys
        retire_vpn_key
        run "$(w 32.run)"
        [ -z "$(own_fingerprints)" ] || LEFT=1
        [ ! -e "$R/state/vpn/key.pk8" ] || LEFT=1
      else
        serve_show
        say "pledge serve does not start: the keys stay"
        LEFT=1
      fi
    fi
    serve_stop
    distrust
  fi
  # A profile that is still installed is the person's to remove: pledge cannot, and its identity is a key of the keychain.
  # Only a profile this run wrote is its to ask about: before the certificate is taken (SEGA) any profile of the identifier is the person's.
  if [ -n "$SITE" ] && { [ -n "$SEGA" ] || [ "$INSTALLED" = 1 ]; }; then
    profile_here "$(w 7.list)"
    there=$?
    if [ "$there" = 0 ] || { [ "$there" = 2 ] && [ "$INSTALLED" = 1 ]; }; then
      say "The profile $SITE VPN is still installed. Remove it in System Settings (Privacy & Security, Profiles, or General, Device Management)."
      again=0
      while [ "$again" -lt 3 ]; do
        put "Press return once it is removed."
        profile_here "$(w 7.list)"
        there=$?
        [ "$there" = 0 ] || break
        again=$((again + 1))
        say "The profile $SITE VPN is still listed."
      done
      [ "$there" != 2 ] || say "profiles list cannot be read: your word is taken that it is removed."
      if [ "$there" = 0 ]; then LEFT=1; say "STILL THERE: the profile $SITE VPN in System Settings"; fi
    fi
  fi
  if [ "$LEFT" = 0 ] && [ -n "$R" ] && [ -d "$R" ]; then rm -rf "$R" && R=''; fi
  if [ "$LEFT" = 0 ] && [ -z "$R" ]; then rm -f "$STATE"; else save; say "STILL THERE: in $R; sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo"; fi
  STEP=''
}

abandon() {
  trap '' HUP INT TERM
  STARTED=0
  rest=''
  for step in $PLAN; do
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
  trap interrupted HUP INT TERM
  undo
  if [ -n "$R" ]; then leave 1; fi
  say "nothing of an earlier run is left"
  leave 0
fi

trap at_exit EXIT
trap interrupted HUP INT TERM
{
  echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "commit of this checkout: $(git -C "$ROOT" rev-parse HEAD 2> /dev/null)"
  echo "release tag $TAG: $(git -C "$ROOT" rev-parse "refs/tags/$TAG^{commit}" 2> /dev/null)"
  echo "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"
  echo "bundle: $BUNDLE_AT; person $PERSON, site $SITE, broker $BROKER, backup $BACKUP"
  echo "second bundle (M5): ${BUNDLE2_AT:-none}; renewal wait (M6): $RENEWAL minutes"
  if [ "$APP" = 1 ]; then echo "part: app"; else echo "part: profiles"; fi
} | while IFS= read -r line; do say "$line"; done
R=$(mktemp -d /tmp/pledge-vpn.XXXXXX) || stop "cannot make the state directory"
mkdir -p "$R/state" "$R/run" && chmod 700 "$R" "$R/state" "$R/run" || stop "cannot make $R/state and $R/run"
export PLEDGE BUNDLE BUNDLE2 PERSON SITE TAG COMMIT12 HOLDER_ID LIB R PEM KEYCHAIN
STARTED=1
save
for n in $PLAN; do
  # A step that ends the run through stop never comes back.
  "s_$n"
done
STARTED=0
summary
if [ "$DIFFS" = 0 ]; then say "every step as expected, or to see"; leave 0; fi
leave 1
