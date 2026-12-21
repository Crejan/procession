#!/bin/sh
# The operator's hand test of the key holder for a Mac as one run: the first signed run of
# ../../doc/holder-for-a-mac.md, then ../../doc/first-approval-on-a-mac.md, step by step, with one record of it. The
# pages say what each step runs and shows. The commands and the expected words are listed below, and --check-pages
# holds each to the row of its step. The operator's, on a Mac, in a terminal of the logged-in session, from
# crates/p-ledge/mac:
#   sh hand-test/run.sh
#   sh hand-test/run.sh --installed       steps 24, 28, 29 and 30a of the first approval alone, against the installed package
#   sh hand-test/run.sh --steps 20,21,22  the first signed run limited to the steps a change owes (below)
#   sh hand-test/run.sh --undo
#   sh hand-test/run.sh --check-pages     (on any machine; runs nothing of the test)
# None takes a value: the commit is the checkout's own, and what else the whole run needs it finds or asks. With the
# package of the release installed, --installed needs no identity, signs nothing, builds only ask-pledge, installs
# nothing, and uses pledge, its key holder and its dialog as the package put them. The keys it makes there lie in the
# person's own group of the keychain: it retires those and no other.
# --steps LIST without --installed is the first signed run limited to the named steps: the setup they need (steps 1, 1a, 5, B
# and 10 to 12: build, sign, load, keys), the named steps, and the undo (steps 40, 41, 44 to 46), and nothing of the first
# approval. Only steps that holder-steps.table names can be named: the table says which files of the key holder each shows. Its
# record is named holder-steps-*.log and has the line `steps: LIST`, and no heading of a whole run: ci/hand-test/session.sh
# counts it for the key holder only on top of a whole record, for the files that changed since.
# Like the whole run it goes beside the installed package: it looks for the holder of its own build only, and ends only that.
# Exit code: 0 every step as expected or to see, or the undo or the check is done; 1 a step differed, the run stopped,
# something is left, or the pages and this script differ; 2 it could not start.
set -u
umask 022
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
MAC=$(cd "$HERE/.." && pwd -P) || exit 2
ROOT=$(cd "$MAC/../../.." && pwd -P) || exit 2
PAGE_H=$MAC/../doc/holder-for-a-mac.md
PAGE_P=$MAC/../doc/first-approval-on-a-mac.md
. "$HERE/found.sh" || exit 2

PLAN_H="0 0a 1 1a 2 3 4 5 6 7 8 A B C D E F G H I J K 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 44 45 46"
PLAN_P="1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 30a 31 32 33 34 35 36 37"
# The limited run: what its steps need before them (the build, the holder's signature, its agent, the tool as pledge, the two
# keys of step 12) and the undo after them. Nothing else of the first signed run is needed by a step the table names.
LIMITED_SETUP="1 1a 5 B 10 11 12"
LIMITED_UNDO="40 41 44 45 46"
HOLDER_TABLE=$HERE/holder-steps.table
# What runs: the whole plan, or what a limited run takes.
RUN_H=$PLAN_H RUN_P=$PLAN_P LIMITED=0
# The steps of the first approval that --installed runs, and the headings of its two blocks.
PLAN_INSTALLED="24 28 29 30a"
HEADING_VALUES='### The values against the installed package'
HEADING_SERVICE='### The stand-in service against the installed package'
# The sh blocks of the pages that the run reads, each under its heading.
BLOCKS="H:### The values, the tool and the agent's property list
H:### The prompt
H:### A planted key
P:## The values, the builds and the signatures
P:## The stand-in service and \`config.json\`
P:## Approvals
P:### The values against the installed package
P:### The stand-in service against the installed package"

# What a step runs and what it expects: H is the first signed run, P the first approval; then the step, a dot and a
# name. Each stands in backquotes in the row of that step on its page.
words() {
  cat <<'WORDS'
H0.run make program TEAM_ID=$TEAM
H0.says CALLER_ID is required
H0a.run make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID
H0a.says PROFILE is required: the provisioning profile, a readable file
H1.run make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID PROFILE=$PROFILE
H1.says wrote build/pledge-key-holder.app and build/pledge-key-holder.entitlements
H1a.run launchctl bootstrap gui/$(id -u) $PWD/build/$HOLDER_ID.asking.plist
H2.run $D list
H2.log tail -n 1 $LOG
H2.closed the holder closed the connection before the version reply
H2.silent no version reply within 10 s
H2.why pledge-key-holder: this build makes and uses no key: it is not signed with the developer identity it was built for
H3.run codesign --force --timestamp --entitlements $HENT --sign $IDENTITY $HAPP
H3.kill launchctl kill SIGTERM $AGENT
H3.signed replacing existing signature
H4.run $D list
H4.log tail -n 1 $LOG
H4.why this build makes and uses no key: it is signed without the hardened runtime
H5.run codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP
H5.kill launchctl kill SIGTERM $AGENT
H6.run codesign --verify --strict --verbose=2 $HAPP
H6.valid valid on disk
H6.satisfies satisfies its Designated Requirement
H7.run codesign --display --verbose=4 $HAPP
H7.identifier Identifier=
H7.flags flags=0x10000(runtime)
H7.authority Authority=Developer ID Application:
H7.team TeamIdentifier=
H7.timestamp Timestamp=
H8.run codesign --display --entitlements - $HAPP
H8.application com.apple.application-identifier
H8.groups keychain-access-groups
H8.team com.apple.developer.team-identifier
HA.run launchctl print $AGENT
HA.idle state = not running
HA.program program =
HA.kill launchctl kill SIGTERM $AGENT
HB.run codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S
HB.signed replacing existing signature
HC.run $D list
HC.log tail -n 2 $LOG
HC.closed the holder closed the connection before the version reply
HC.refused pledge-key-holder: the caller is not allowed: it does not satisfy pledge's requirement
HD.run $S list
HD.log tail -n 1 $LOG
HD.version version 1, asks: true
HD.passed serving a caller that passed as pledge
HE.run launchctl kickstart $AGENT; launchctl kill SIGSTOP $AGENT; $D --exec-after-send $S list & sleep 3; launchctl kill SIGCONT $AGENT; wait; sleep 1; tail -n 3 $LOG
HE.sent sent as the unsigned tool; becoming the signed one by exec
HE.waiting waiting 10 s, sending nothing
HE.refused the caller is not allowed: it does not satisfy pledge's requirement
HE.passed serving a caller that passed as pledge
HE.gone a connection ended before its first message
HF.run codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S
HF.list $S list
HF.log tail -n 1 $LOG
HG.run codesign --force --options runtime --timestamp --identifier $CALLER_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $S
HG.list $S list
HG.log tail -n 1 $LOG
HH.run codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S
HH.list $S list
HH.version version 1, asks: true
HI.run codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S
HJ.run codesign --force --options runtime --timestamp --identifier $HOLDER_ID.other --entitlements $HENT --sign $IDENTITY $HAPP
HJ.list launchctl kill SIGTERM $AGENT; sleep 1; $S list
HJ.why pledge-key-holder: this build makes and uses no key:
HJ.closed the holder closed the connection before the version reply
HJ.silent no version reply within 10 s
HJ.never version 1
HJ.again codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP
HJ.kill launchctl kill SIGTERM $AGENT
HK.run sleep 2; pgrep -fl "^$H"
HK.print launchctl print $AGENT
H9.run $S list
H9.version version 1, asks: true
H9.closed the holder closed the connection before the version reply
H9.silent no version reply
H10.run $S create automatic
H10.made made
H10.key ecdsa-sha2-nistp256 AAAA...
H10.account keychain account
H11.run $S create confirmed
H12.run $S list
H12.automatic automatic, protection none
H12.confirmed confirmed, protection presence
H13.handle security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT
H13.secret security find-generic-password -s pledge-key-holder.secret -a own
H13.none The specified item could not be found in the keychain.
H14.run $S sign $A --times 3
H14.done done, a signature of
H15.run pgrep -fl "^$H"
H16.run $S sign $C
H16.prompt pledge (approval): check the key holder by hand
H16.done done, a signature of
H16.failed failed, system:
H17.run $S sign $C --times 2
H18.run $S sign $C
H18.done done
H19.run $S sign $C
H19.declined declined
H20.run $S sign $C --timeout 5000
H20.says closed at the deadline
H21.run $S sign $C --stop-after 3000
H21.stop stop
H21.says closed by stop
H22.run $S sign $C --stop-after 0
H22.says closed by stop
H23.run sleep 8; $S sign $C
H23.says after 0.0 s: cannot ask now
H24.run $S sign $C
H24.declined declined
H25.run $S check
H25.prompt pledge (confirm): check the key holder by hand
H25.done done
H26.wrote wrote
H26.good Good "file" signature for tester with ECDSA key SHA256:
H27.run $S sign $C
H27.done done
H28.run security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT -w
H28.none The specified item could not be found in the keychain.
H29.run security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT
H29.stop password has been deleted.
H30.run $S list
H31.run $S sign $A
H31.done done, a signature of
H32.run security add-generic-password -s pledge-key-holder.handle -a $ACCOUNT -l planted -w planted
H33.list $S list
H33.sign $S sign $A
H34.run security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT
H34.deleted password has been deleted.
H35.run security add-generic-password -s pledge-key-holder.key -a $PLANTED -l planted -X $PLANTED_KEY -A
H36.run security add-generic-password -s pledge-key-holder.handle -a $PLANTED -l planted -X $PLANTED_HANDLE -A
H37.run $S list
H37.stop planted by hand
H38.run $S sign 2
H38.says no key of that number
H39.find security find-generic-password -s pledge-key-holder.key -a $PLANTED
H39.key security delete-generic-password -s pledge-key-holder.key -a $PLANTED
H39.handle security delete-generic-password -s pledge-key-holder.handle -a $PLANTED
H39.label <blob>="planted"
H39.deleted password has been deleted.
H40.list $S list
H40.retire $S retire 0
H40.done done
H41.run $S list
H41.version version 1, asks: true
H44.run launchctl bootout $AGENT
H45.print launchctl print $AGENT
H45.pgrep pgrep -fl "^$H"
H46.run make clean; rm -r $T
P1.run cargo build --release -p p-ledge --bins --examples
P1.says Finished
P1.installed cargo build --release -p p-ledge --example ask-pledge
P2.run make -C $M clean && make -C $M program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID PROFILE=$PROFILE && make -C $M dialog agent HOLDER_ID=$HOLDER_ID
P2.says wrote build/pledge-key-holder.app and build/pledge-key-holder.entitlements
P3.run codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP
P3.signed replacing existing signature
P4.run codesign --force --options runtime --timestamp --identifier $DIALOG_ID --sign $IDENTITY $W
P5.run codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $P
P6.run codesign --verify --strict --verbose=2 $HAPP $W $P
P6.valid valid on disk
P6.satisfies satisfies its Designated Requirement
P7.look ls -d /usr/local/libexec
P7.run sudo mkdir -p $LIB && sudo install -o root -g wheel -m 0755 $W $LIB/
P8.run ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-dialog
P9.run codesign --verify --strict $LIB/pledge-dialog
P10.run cat $R/state/config.json
P10.person person
P10.hosts hosts
P10.service key_holder_service
P10.dialog dialog
P11.asking launchctl bootstrap gui/$(id -u) $M/build/$HOLDER_ID.asking.plist
P11.automatic launchctl bootstrap gui/$(id -u) $M/build/$HOLDER_ID.automatic.plist
P11.print1 launchctl print gui/$(id -u)/$HOLDER_ID.asking
P11.print2 launchctl print gui/$(id -u)/$HOLDER_ID.automatic
P11.idle state = not running
P11.program program =
P12.run $P serve --state-dir $R/state --socket-dir $R/run
P12.directories pledge: use these directories with every command:
P12.notice pledge: the keys are held by the key holder that config.json names, and a presence check is its prompt.
P12.serving pledge: serving. SSH agent socket:
P12.installed pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.
P13.run pgrep -fl "^$H"
P13.log tail -n 2 $LOG
P13.passed serving a caller that passed as pledge
P14.run $P status --state-dir $R/state --socket-dir $R/run
P14.person person: tester
P14.broker broker: not configured
P14.keys keys:
P14.none none
P15.run ls $R/state
P15.config config.json
P15.record record.jsonl
P15.own own-keys.json
P15.dir keys
P16.run $P keys create delegation --state-dir $R/state --socket-dir $R/run
P16.prompt pledge (confirm): make the delegation key, for an agent's certificate (never offered on the SSH agent socket)
P16.start ecdsa-sha2-nistp256
P16.end pledge delegation
P17.run $P keys create confirmed --state-dir $R/state --socket-dir $R/run
P17.prompt pledge (confirm): make the confirmed key, for approvals the person was asked for (never offered on the SSH agent socket)
P17.end pledge confirmed
P18.run $P keys create automatic --state-dir $R/state --socket-dir $R/run
P18.prompt pledge (confirm): make the automatic key, for approvals in mode automatic (never offered on the SSH agent socket)
P18.end pledge automatic
P19.run $P keys create confirmed --state-dir $R/state --socket-dir $R/run
P19.says pledge keys: already-exists
P20.run $P keys list --state-dir $R/state --socket-dir $R/run
P20.presence presence, usable
P20.none none, usable
P20.notown not-own
P20.ended ended
P21.run $P keys list --format json --state-dir $R/state --socket-dir $R/run > $R/keys.json; cat $R/state/own-keys.json
P21.public public
P21.purpose purpose
P21.protection protection
P21.made made
P22.run $P agents start --groups admins --service mac.example/probe=http://127.0.0.1:8443/mcp --output $R/bundle --state-dir $R/state --socket-dir $R/run
P22.title start an agent for tester
P22.button Go on to the touch
P22.prompt pledge (delegation): issue a delegation for tester: 1 groups, valid 28800 seconds
P22.issued pledge: delegation SHA256:
P22.until valid until
P22.gave unavailable
P23.run ask_pledge --rating harmless
P23.submitted submitted: hand check of probe on mac.example, rated harmless
P23.says approved: an automatic approval, verified with ssh-keygen
P24.run ask_pledge --rating internal --param first=touch --deadline 600
P24.submitted submitted:
P24.window pledge
P24.title an agent asks for this to be carried out
P24.prompt pledge (approval): approve hand check of probe on mac.example
P24.says approved: a confirmed approval, verified with ssh-keygen
P25.run ask_pledge --rating internal
P25.says approved: a confirmed approval
P26.run ask_pledge --rating internal
P26.says declined
P27.run ask_pledge --rating internal
P27.says declined
P28.run ask_pledge --rating internal --deadline 20
P28.says expired
P29.run ask_pledge --rating internal --deadline 60
P29.kill pkill -f pledge-first-approval/pledge-dialog
P29.installed pkill -P $(pgrep -f "serve --state-dir $R/state ") -f libexec/pledge/pledge-dialog
P29.says refused: unavailable
P29.ended pledge: the dialog program ended without an answer
P30.run sleep 5; ask_pledge --rating internal --deadline 60
P30a.list $P agents list --state-dir $R/state --socket-dir $R/run
P30a.run ask_pledge --rating internal --deadline 90
P30a.submitted submitted:
P30a.withdraw $P agents withdraw SHA256:... --state-dir $R/state --socket-dir $R/run
P30a.says refused: delegation-withdrawn
P31.run $P history --verify --state-dir $R/state --socket-dir $R/run
P31.created event key-created
P31.issued delegation-issued
P31.confirmed key=confirmed
P31.automatic key=automatic
P31.why why=the request's dialog could not be shown or broke: nothing is approved without it
P31.verified pledge: the record verified:
P31.breaks the record breaks
P32.list $P keys list --state-dir $R/state --socket-dir $R/run
P32.retire $P keys retire SHA256:... --state-dir $R/state --socket-dir $R/run
P32.delegation pledge (delegation): retire the key
P32.approval pledge (approval): retire the key
P32.confirm pledge (confirm): retire the key
P33.run $P keys list --state-dir $R/state --socket-dir $R/run
P34.run pgrep -fl "^$H"
P35.asking launchctl bootout gui/$(id -u)/$HOLDER_ID.asking
P35.automatic launchctl bootout gui/$(id -u)/$HOLDER_ID.automatic
P35.print1 launchctl print gui/$(id -u)/$HOLDER_ID.asking
P35.print2 launchctl print gui/$(id -u)/$HOLDER_ID.automatic
P36.run sudo rm -r $LIB
P36.libexec sudo rmdir /usr/local/libexec
P37.run rm -r $R; rm $P $A; make -C $M clean
WORDS
}

# table_lines: the lines of the table of the limited run: a file and its steps.
table_lines() { grep -E '^[^# ]' "$HOLDER_TABLE" 2> /dev/null; }
# The steps a limited run takes, in the order of the plan: those the table names.
limited_steps() {
  for id in $PLAN_H; do
    table_lines | awk '{ print $2 }' | tr ',' '\n' | grep -qx "$id" && echo "$id"
  done
}

# w NAME: the words of NAME. A name this script uses and does not list is its fault.
w() {
  words | awk -v id="$1" '$1 == id { sub(/^[^ ]+ /, ""); print; found = 1 } END { exit !found }' && return
  echo "run.sh: no words are listed as $1" >&2
  kill -TERM $$
}

page_of() { if [ "$1" = H ]; then printf '%s' "$PAGE_H"; else printf '%s' "$PAGE_P"; fi; }

# rows PAGE: the rows of the steps of the run on that page.
rows() {
  if [ "$1" = H ]; then
    sed -n '/^## The first signed run$/,/^## A Mac whose earlier build made keys$/p' "$PAGE_H"
  else
    sed -n '/^## The values, the builds and the signatures$/,$p' "$PAGE_P"
  fi | grep -E '^\| ([0-9]+[a-z]?|[A-K]) \|'
}

# block FILE HEADING: the lines of the first sh block under that heading.
block() {
  HEADING=$2 awk '$0 == ENVIRON["HEADING"] { under = 1; next }
    under && /^```sh$/ { inside = 1; next }
    inside && /^```$/ { exit }
    inside' "$1"
}

# -- the check of the pages ----------------------------------------------------------------------------------------------
check_pages() {
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/hand-test-check.XXXXXX") || exit 2
  : > "$tmp/bad"
  for page in H P; do
    if [ "$page" = H ]; then plan=$PLAN_H; else plan=$PLAN_P; fi
    on_page=$(rows "$page" | sed -E 's/^\| ([^ ]+) \|.*/\1/' | tr '\n' ' ')
    [ "$on_page" = "$plan " ] || printf '%s\n' "the steps of $(page_of "$page") are: $on_page" "the script runs: $plan" >> "$tmp/bad"
    for step in $plan; do
      grep -q "^s_$page$step()" "$HERE/run.sh" || echo "the script has no step s_$page$step" >> "$tmp/bad"
    done
  done
  # The limited run's setup and undo are steps of the first signed run, and the table names steps that are neither of them,
  # each file under the key holder's paths, its steps in the order of the page.
  for step in $LIMITED_SETUP $LIMITED_UNDO; do
    case " $PLAN_H " in *" $step "*) ;; *) echo "the limited run has the step $step, which the first signed run has not" >> "$tmp/bad" ;; esac
  done
  [ -n "$(table_lines)" ] || echo "holder-steps.table names no file" >> "$tmp/bad"
  # A file the table gives no step is one no shipped holder is built from: the program's rule of the Makefile does not name the fake.
  if [ -f "$MAC/Makefile" ] && table_lines | grep -q ' -$'; then
    ! grep -E '^\$\(PROGRAM\):' "$MAC/Makefile" | grep -q 'FAKE' || echo "holder-steps.table gives the fake no step, and the Makefile builds the program from it" >> "$tmp/bad"
  fi
  table_lines | while read -r file steps; do
    case "$file" in
      crates/p-ledge/mac/src/*|crates/p-ledge/mac/service/*) ;;
      *) echo "holder-steps.table: $file is no file of the key holder" >> "$tmp/bad" ;;
    esac
    in_order=''
    for step in $PLAN_H; do
      case ",$steps," in *",$step,"*) in_order="${in_order:+$in_order,}$step" ;; esac
    done
    [ "$steps" = - ] || [ "$in_order" = "$steps" ] || echo "holder-steps.table: the steps of $file are $steps, and those of the page in its order $in_order" >> "$tmp/bad"
    for step in $(printf '%s' "$steps" | tr ',' ' '); do
      case " $LIMITED_SETUP $LIMITED_UNDO " in *" $step "*) echo "holder-steps.table: step $step of $file is in the limited run's setup or undo" >> "$tmp/bad" ;; esac
    done
  done
  words | awk '{ name = $1; sub(/^[^ ]+ /, ""); print name "\t" $0 }' > "$tmp/words"
  cut -f 1 "$tmp/words" | sort | uniq -d | sed 's/^/listed twice: /' >> "$tmp/bad"
  tab=$(printf '\t')
  while IFS=$tab read -r name text; do
    step=${name%%.*}
    number=${step#?}
    page=${step%"$number"}
    # A span on a page may end in a blank, as `program = ` does.
    rows "$page" | grep -E "^\| $number \|" | grep -qF -e "\`$text\`" -e "\`$text \`" \
      || echo "$name: the row of step $number of $(page_of "$page") has no \`$text\`" >> "$tmp/bad"
    grep -qE "w $step\.${name#*.}([^A-Za-z0-9]|\$)" "$HERE/run.sh" || echo "$name: listed and not used" >> "$tmp/bad"
  done < "$tmp/words"
  grep -oE 'w [HP][0-9A-Za-z]+\.[a-z0-9]+' "$HERE/run.sh" | cut -d ' ' -f 2 | sort -u > "$tmp/used"
  while read -r name; do
    cut -f 1 "$tmp/words" | grep -qxF "$name" || echo "$name: used and not listed" >> "$tmp/bad"
  done < "$tmp/used"
  printf '%s\n' "$BLOCKS" > "$tmp/blocks"
  while IFS= read -r line; do
    heading=${line#?:}
    [ -n "$(block "$(page_of "${line%%:*}")" "$heading")" ] || echo "no sh block under \"$heading\"" >> "$tmp/bad"
  done < "$tmp/blocks"
  if [ -s "$tmp/bad" ]; then
    cat "$tmp/bad"
    rm -rf "$tmp"
    echo "the pages and the script differ"
    exit 1
  fi
  echo "the pages and the script name the same steps, commands and words"
  rm -rf "$tmp"
  exit 0
}

# -- arguments -------------------------------------------------------------------------------------------------------------
usage() {
  LIMITED_STEPS_SAID=$(limited_steps | tr '\n' ',' | sed 's/,$//')
  cat <<USAGE
usage, from crates/p-ledge/mac:
  sh hand-test/run.sh
      the first signed run, then the first approval on a Mac
  sh hand-test/run.sh --installed [--steps LIST]
      steps 24, 28, 29 and 30a of the first approval alone, against the installed package's pledge, key holder and
      dialog; with --steps those of them named, with commas between
  sh hand-test/run.sh --steps LIST
      the first signed run limited to the steps of the table hand-test/holder-steps.table that are named, with commas
      between: the setup they need, those steps, the undo, and nothing of the first approval. Its record has the line
      steps: LIST. The steps that can be named: ${LIMITED_STEPS_SAID}
  sh hand-test/run.sh --undo
      removes what an earlier run left, and says what is still there
  sh hand-test/run.sh --check-pages
      compares the script with its two pages and runs nothing else
  For a test; without them they are found, and what cannot be found is asked:
  --commit COMMIT   HEAD must be that commit, or descend from it with crates/ and the workspace files unchanged;
                    without it, the checkout's own commit
  --team, --identity, --caller-id, --profile
                    also taken from TEAM, IDENTITY, CALLER_ID and PROFILE in the environment. Team and identity are
                    those of the keychain's Developer ID Application identity; CALLER_ID and the profile are read
                    from the downloaded profile for hand checks
USAGE
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; exit 2; }

MODE=run COMMIT='' STEPS=''
# The owner's values, taken out of the environment: make would read CALLER_ID and PROFILE there, and steps 0 and 0a
# run make without them.
for name in TEAM IDENTITY CALLER_ID PROFILE; do
  eval "value=\${$name:-}"
  unset "$name"
  eval "$name=\$value"
done
while [ "$#" -gt 0 ]; do
  case "$1" in
    --commit) [ "$#" -ge 2 ] || refuse "--commit needs a commit"; COMMIT=$2; shift 2 ;;
    --team) [ "$#" -ge 2 ] || refuse "--team needs the team's identifier"; TEAM=$2; shift 2 ;;
    --identity) [ "$#" -ge 2 ] || refuse "--identity needs the identity's hash"; IDENTITY=$2; shift 2 ;;
    --caller-id) [ "$#" -ge 2 ] || refuse "--caller-id needs an identifier"; CALLER_ID=$2; shift 2 ;;
    --profile) [ "$#" -ge 2 ] || refuse "--profile needs a path"; PROFILE=$2; shift 2 ;;
    --installed) MODE=installed; shift ;;
    --steps) [ "$#" -ge 2 ] || refuse "--steps needs the steps, with commas between"; STEPS=$2; shift 2 ;;
    --undo) MODE=undo; shift ;;
    --check-pages) check_pages ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; refuse "an argument this script does not have: $1" ;;
  esac
done
# The release's identifier: a run under it would boot out the package's services and end its key holder.
RELEASE_CALLER_ID=de.c-it-work.procession.pledge
is_the_release() { [ "$(printf '%s' "$1" | tr 'A-Z' 'a-z')" = "$RELEASE_CALLER_ID" ]; }
[ -z "$CALLER_ID" ] || ! is_the_release "$CALLER_ID" \
  || refuse "CALLER_ID $CALLER_ID is the release's: its key holder and its services are the person's own, not a hand check's. Take the identifier of the App ID for hand checks"
if [ -n "$STEPS" ]; then
  [ "$MODE" != undo ] || refuse "--steps goes with the run or with --installed"
  if [ "$MODE" = installed ]; then offered=$PLAN_INSTALLED; else offered=$(limited_steps | tr '\n' ' '); fi
  chosen=''
  for id in $offered; do
    case ",$STEPS," in *",$id,"*) chosen="${chosen:+$chosen }$id" ;; esac
  done
  [ "$(printf '%s' "$chosen" | tr ' ' ',')" = "$STEPS" ] \
    || refuse "--steps takes steps of $(printf '%s' "$offered" | sed 's/ *$//' | tr ' ' ','), in that order: $STEPS"
  if [ "$MODE" = installed ]; then
    PLAN_INSTALLED=$chosen
  else
    # The first signed run, limited: the setup, the named steps, the undo, and nothing of the first approval.
    RUN_H="$LIMITED_SETUP $chosen $LIMITED_UNDO" RUN_P='' LIMITED=1
  fi
fi
if [ -n "$COMMIT" ]; then
  case "$COMMIT" in *[!0-9a-f]*) refuse "--commit takes a commit's hash: $COMMIT" ;; esac
  [ "${#COMMIT}" -ge 7 ] || refuse "--commit takes at least seven digits of the hash"
fi

# The system's tools first, never one of the same name from a directory of the account; cargo from where it is.
CARGO_FOUND=$(command -v cargo 2> /dev/null)
[ -n "$CARGO_FOUND" ] || CARGO_FOUND=${HOME:-}/.cargo/bin/cargo
PATH=/usr/bin:/bin:/usr/sbin:/sbin:$(dirname "$CARGO_FOUND")
export PATH
# Nothing of the caller's environment decides what is built or where.
unset SWIFTC SWIFTFLAGS MAKEFLAGS MFLAGS MAKEFILES CARGO_TARGET_DIR TEAM_ID HOLDER_ID CDPATH

[ "$(uname -s)" = Darwin ] || refuse "this is no Mac"
[ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
case "${HOME:-}" in /*) ;; *) refuse "HOME is not set" ;; esac
case "$ROOT" in *[!A-Za-z0-9._/@+-]*) refuse "the commands of the pages do not take a checkout under this path: $ROOT" ;; esac
CALLED_FROM=$(pwd)
cd "$MAC" || refuse "cannot enter $MAC"

RECORDS=$HOME/procession-archives/hand-checks
STATE=$RECORDS/first-approval.state
STATE_I=$RECORDS/installed-approval.state
mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
KIND=full
if [ "$MODE" = installed ] || { [ "$MODE" = undo ] && [ -e "$STATE_I" ]; }; then KIND=installed; fi
if [ "$KIND" = installed ]; then RECORD=$RECORDS/installed-approval-$(date -u +%Y%m%dT%H%M%SZ).log
elif [ "$LIMITED" = 1 ]; then RECORD=$RECORDS/holder-steps-$(date -u +%Y%m%dT%H%M%SZ).log
else RECORD=$RECORDS/first-approval-$(date -u +%Y%m%dT%H%M%SZ).log
fi
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/hand-test.XXXXXX") || refuse "cannot make a temporary directory"
case "$WORK" in *[!A-Za-z0-9._/@+-]*) refuse "the commands of the pages do not take a temporary directory under this path: $WORK" ;; esac
: > "$WORK/verdicts"
# run_dir: the run's directory, in $TMPDIR as the page's `mktemp -d` makes it on Linux. On a Mac `mktemp -d` without a template
# takes the user's own temporary directory (under /var/folders) whatever TMPDIR says, so that a run given another TMPDIR
# (the flow test's) would work, and end its pledge serve, outside of it.
run_dir() { mktemp -d "${TMPDIR:-/tmp}/tmp.XXXXXX"; }
TTY=/dev/tty
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to ask on: run it in Terminal"
exec 3< "$TTY"

STARTED=0 STEP='' RAN=' ' RC=0 DIFF=0 DIFFS=0 ANSWER='' MARK=0 SHOWN=0 SERVING=0 HEAD_NOW='' NAMED=''
KEYS_H=0 KEYS_P=0 PLANT_ACCOUNT=0 PLANT_KEY=0 LIB_MADE=0 LIBEXEC_WAS=1 PART='' R='' T='' ACCOUNT='' PLANTED='' LEFT=''
MADE='' VERSION_SAID=''

# -- what is printed: on the terminal and in the record ------------------------------------------------------------------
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

# What --undo needs after this process is gone. Every value was held to a form without quotes.
save() {
  if [ "$KIND" = installed ]; then
    printf "R='%s'\nMADE='%s'\nKEYS_P='%s'\n" "$R" "$MADE" "$KEYS_P" > "$STATE_I"
    return
  fi
  {
    for name in CALLER_ID TEAM IDENTITY R T ACCOUNT PLANTED KEYS_H KEYS_P PLANT_ACCOUNT PLANT_KEY LIB_MADE LIBEXEC_WAS PART; do
      eval "value=\${$name}"
      printf "%s='%s'\n" "$name" "$value"
    done
    # The checkout whose build the run made: an undo from another one ends and removes nothing of it.
    printf "MAC_SAVED='%s'\n" "$MAC"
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

# set_here LINE: a line of a page that sets what later lines use.
set_here() {
  say "+ $1"
  eval "$1" || stop "this line of the page failed"
}

# page_block PAGE HEADING: the block's lines, one by one: what sets a value here, the rest as commands. The owner's
# values, written ... on the page, are the script's already; the line for a second terminal is left out. What the
# commands printed is in $WORK/block.out.
page_block() {
  block "$(page_of "$1")" "$2" > "$WORK/block"
  [ -s "$WORK/block" ] || stop "no block under \"$2\""
  : > "$WORK/block.out"
  while IFS= read -r line <&5; do
    case "$line" in
      ''|'#'*|'typeset '*) ;;
      [A-Z]*=...*) ;;
      'cd '*|[A-Z]=*|[A-Z][A-Z_]*=*|'ask_pledge()'*) set_here "$line" ;;
      *) run "$line"
         cat "$WORK/out" >> "$WORK/block.out"
         [ "$RC" = 0 ] || stop "a command of the block under \"$2\" ended with status $RC" ;;
    esac
  done 5< "$WORK/block"
}

# -- verdicts ----------------------------------------------------------------------------------------------------------------
begin() {
  STEP=$1
  DIFF=0
  : > "$WORK/seen"
  say ""
  say "== $PART, step ${STEP#?}"
}

differ() {
  DIFF=1
  DIFFS=$((DIFFS + 1))
  say "differs: $*"
  printf '%s: differs: %s\n' "$STEP" "$*" >> "$WORK/verdicts"
}

see() {
  say "to see: $*"
  printf '%s: to see: %s\n' "$STEP" "$*" >> "$WORK/seen"
}

finish() {
  if [ "$DIFF" = 0 ]; then
    say "as expected"
    echo "$STEP: as expected" >> "$WORK/verdicts"
  fi
  cat "$WORK/seen" >> "$WORK/verdicts"
  RAN="$RAN$STEP "
  STEP=''
}

# stop WORDS: before the steps, or among them: then the undo, what was not run, status 1.
stop() {
  say "STOP: $*"
  if [ "$STEP" = undo ] || [ "$STEP" = end ]; then
    say "the undo or the result did not finish: in $MAC, sh hand-test/run.sh --undo"
    leave 1
  fi
  if [ "$STARTED" = 0 ]; then
    say "NOT DONE: nothing was run"
    leave 1
  fi
  if [ -n "$STEP" ]; then
    printf '%s: STOP: %s\n' "$STEP" "$*" >> "$WORK/verdicts"
    cat "$WORK/seen" >> "$WORK/verdicts"
    # A step that showed what stops the run was run; one that was interrupted was not.
    case "$1" in interrupted*) ;; *) RAN="$RAN$STEP " ;; esac
  fi
  abandon "$1"
}

# said: what the last command printed, on one line.
said() {
  if [ -s "$WORK/out" ]; then
    grep -v '^$' "$WORK/out" | tail -n 4 | awk 'NR > 1 { printf " / " } { printf "%s", $0 } END { print "" }'
  else
    echo "nothing (exit $RC)"
  fi
}

has() { grep -qF -- "$1" "$WORK/out"; }
expect() { has "$1" || differ "expected \"$1\"; it said: $(said)"; }
expect_silent() { { [ "$RC" = 0 ] && [ ! -s "$WORK/out" ]; } || differ "expected no output; it said: $(said) (exit $RC)"; }
expect_nothing() { [ ! -s "$WORK/out" ] || differ "expected no output; it said: $(said)"; }
# expect_only LINE: every line that is not empty is LINE, and there is one.
expect_only() {
  other=$(grep -v '^$' "$WORK/out" | grep -vxF -- "$1" | head -n 1)
  [ -z "$other" ] || differ "$other"
  grep -qxF -- "$1" "$WORK/out" || differ "expected the line \"$1\"; it said: $(said)"
}
# expect_count N WORDS: N lines hold WORDS.
expect_count() {
  found=$(grep -cF -- "$2" "$WORK/out")
  [ "$found" = "$1" ] || differ "expected $1 lines with \"$2\", found $found; it said: $(said)"
}
# took LOW HIGH: the tool's time, `after N s`, is LOW or more and below HIGH. It counts from the request to the reply,
# so it holds the closing of the prompt.
took() {
  t=$(sed -n 's/.*after \([0-9][0-9]*\.[0-9]\) s:.*/\1/p' "$WORK/out" | tail -n 1)
  { [ -n "$t" ] && awk -v t="$t" -v lo="$1" -v hi="$2" 'BEGIN { exit !(t >= lo && t < hi) }'; } \
    || differ "expected after $1 s, below $2 s; it said: $(said)"
}
# must: the last command has to have succeeded, since nothing after it could run.
must() { [ "$RC" = 0 ] || stop "step ${STEP#?} failed (exit $RC): $(said)"; }

# -- the person --------------------------------------------------------------------------------------------------------------
# drop_typed: takes away what was typed and not yet read, so that it is not taken for the next answer.
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }
put() {
  drop_typed
  say "$1"
  ANSWER=''
  read -r ANSWER <&3 || stop "no answer can be read from the terminal"
  printf 'answer: %s\n' "$ANSWER" >> "$RECORD"
}
ready() { put "$* Press return to go on."; }
# ask WORDS: put, and again while nothing is typed: an empty answer says nothing.
ask() {
  put "$1"
  while [ -z "$ANSWER" ]; do put "Nothing was typed. $1"; done
}
was() {
  ask "Was it so: $* Type y, or what you saw instead:"
  [ "$ANSWER" = y ] || differ "not \"$*\" but: $ANSWER"
}
tell() {
  ask "To see: $* Type what you saw:"
  see "$* $ANSWER"
}
# no_dialog QUESTION: no or yes, nothing else; a dialog that came is a difference, with its whole text.
no_dialog() {
  ANSWER=''
  until [ "$ANSWER" = no ] || [ "$ANSWER" = yes ]; do put "$1 Type no or yes:"; done
  [ "$ANSWER" = yes ] || return 0
  ask "Type the dialog's whole text as it stood, with the program and the keychain it names:"
  differ "a dialog came: $ANSWER"
}
# prompt_text WORDS: the system's prompt, whole, as the person read it.
prompt_text() {
  ask "Type the whole text of the system's prompt as it stood (or y if it only matters that it ended in: $1):"
  case "$ANSWER" in
    y) ;;
    *"$1"*) see "the prompt's whole text: $ANSWER" ;;
    *) differ "the prompt said: $ANSWER" ;;
  esac
}

# -- the holder's log and processes ------------------------------------------------------------------------------------------
mark() { MARK=$(cat "$LOG" 2> /dev/null | wc -l | tr -d ' '); }
# new: what the holder wrote since mark, in $WORK/new.
new() {
  sleep 1
  tail -n "+$((MARK + 1))" "$LOG" > "$WORK/new" 2> /dev/null
}
newly() { grep -qF -- "$1" "$WORK/new"; }
logged() { tr '\n' ';' < "$WORK/new"; }
# Any key holder of the account: the run's, another checkout's, the installed package's.
holder_runs() { pgrep -f pledge-key-holder > /dev/null 2>&1; }
# The program of the run's own holder, as a pattern for the start of a command line (the dots of the path escaped).
own_holder_pattern() { printf '^%s' "$(printf '%s' "$HOLDER_PROGRAM" | sed 's/[.+]/\\&/g')"; }
own_holder_runs() { pgrep -f "$(own_holder_pattern)" > /dev/null 2>&1; }
# end_holder LINE: the page's kill, only if a holder of this run shows.
end_holder() {
  run "pgrep -fl \"^\$H\""
  if [ "$RC" = 0 ]; then
    run "$1"
    sleep 1
  fi
}
quote_log() {
  if [ -f "${LOG:-}" ]; then
    say "-- the holder's log, whole:"
    quote "$LOG"
  fi
}

# signing LINE: a codesign with the identity. It works whether the keychain asks or not.
signing() {
  say "codesign: if the keychain asks for its password, Allow, never Always Allow. If it does not ask, nothing is to do."
  run "$1"
  must
}

# -- pledge serve and what runs beside the script ---------------------------------------------------------------------------
# serve_start LINE: pledge serve in the background; what it asks is answered through descriptor 4.
serve_start() {
  rm -f "$WORK/serve.rc" "$WORK/serve.in"
  : > "$WORK/serve.out"
  SHOWN=0
  mkfifo "$WORK/serve.in" || return 1
  say "+ $1   (in the background)"
  { ( eval "$1" ) >> "$WORK/serve.out" 2>&1; echo "$?" > "$WORK/serve.rc"; } < "$WORK/serve.in" &
  exec 4> "$WORK/serve.in"
  SERVING=1
}

# serve_show: what pledge serve printed and the record does not have yet.
serve_show() {
  # By bytes: what pledge asks ends in no new line.
  size=$(wc -c < "$WORK/serve.out" | tr -d ' ')
  : > "$WORK/serve.new"
  [ "$size" -le "$SHOWN" ] || tail -c "+$((SHOWN + 1))" "$WORK/serve.out" | head -c "$((size - SHOWN))" > "$WORK/serve.new"
  if [ -s "$WORK/serve.new" ]; then
    say "-- from pledge serve:"
    quote "$WORK/serve.new"
    [ -z "$(tail -c 1 "$WORK/serve.new")" ] || say ""
  fi
  SHOWN=$size
}

# await FILE WORDS SECONDS ENDED: until FILE holds WORDS; not once ENDED is there or the time is up.
await() {
  waited=0
  until grep -qF -- "$2" "$1"; do
    { [ ! -s "$4" ] && [ "$waited" -lt "$3" ]; } || return 1
    sleep 1
    waited=$((waited + 1))
  done
}

serve_stop() {
  [ "$SERVING" = 1 ] || return 0
  if [ ! -s "$WORK/serve.rc" ]; then
    # This run's pledge serve alone, by its state directory; the path is matched as it is written.
    pattern="serve --state-dir $(printf '%s' "$R" | sed 's/[.+]/\\&/g')/state "
    run "pkill -f '$pattern'"
    waited=0
    until [ -s "$WORK/serve.rc" ]; do
      [ "$waited" -lt 10 ] || { run "pkill -9 -f '$pattern'"; break; }
      sleep 1
      waited=$((waited + 1))
    done
  fi
  exec 4>&-
  SERVING=0
  serve_show
}

# beside LINE: runs LINE while the script goes on; ended SECONDS waits for it.
beside() {
  rm -f "$WORK/beside.rc"
  : > "$WORK/beside.out"
  say "+ $1   (in the background)"
  { ( eval "$1" ) > "$WORK/beside.out" 2>&1; echo "$?" > "$WORK/beside.rc"; } < /dev/null &
}
ended() {
  waited=0
  until [ -s "$WORK/beside.rc" ]; do
    if [ "$waited" -ge "$1" ]; then
      differ "the command did not end within $1 s"
      break
    fi
    sleep 1
    waited=$((waited + 1))
  done
  cp "$WORK/beside.out" "$WORK/out"
  quote "$WORK/out"
  RC=$(cat "$WORK/beside.rc" 2> /dev/null || echo 255)
  say "(exit $RC)"
}

# -- the first signed run ----------------------------------------------------------------------------------------------------
s_H0() { run "$(w H0.run)"; [ "$RC" != 0 ] || differ "make did not stop"; expect "$(w H0.says)"; }
s_H0a() { run "$(w H0a.run)"; [ "$RC" != 0 ] || differ "make did not stop"; expect "$(w H0a.says)"; }
s_H1() {
  run "$(w H1.run)"
  must
  expect "$(w H1.says)"
  see "$(grep -c 'warning:' "$WORK/out") lines of the compiler say warning:"
}
s_H1a() { run "$(w H1a.run)"; must; expect_silent; }

# refusing STEP: a holder that must refuse itself, as steps 2 and 4 have it.
refusing() {
  mark
  run "$1"
  if has "$(w H2.closed)"; then see "the tool said: $(w H2.closed)"
  elif has "$(w H2.silent)"; then see "the tool said: $(w H2.silent)"
  else differ "$(said)"
  fi
  run "$2"
  new
  if [ ! -s "$WORK/new" ]; then
    see "the log gained nothing: the system does not start this build"
  elif newly "$3"; then
    see "the holder's line stands $(grep -cF -- "$3" "$WORK/new") times"
  else
    differ "the log gained: $(logged)"
  fi
}
s_H2() { refusing "$(w H2.run)" "$(w H2.log)" "$(w H2.why)"; }
s_H3() { signing "$(w H3.run)"; expect "$(w H3.signed)"; end_holder "$(w H3.kill)"; }
s_H4() { refusing "$(w H4.run)" "$(w H4.log)" "$(w H4.why)"; }
s_H5() { signing "$(w H5.run)"; expect "$(w H3.signed)"; end_holder "$(w H5.kill)"; }
s_H6() { run "$(w H6.run)"; expect "$(w H6.valid)"; expect "$(w H6.satisfies)"; }
s_H7() {
  run "$(w H7.run)"
  expect "$(w H7.identifier)$HOLDER_ID"
  expect "$(w H7.flags)"
  expect "$(w H7.authority)"
  expect "$(w H7.team)$TEAM"
  expect "$(w H7.timestamp)"
}
s_H8() {
  run "$(w H8.run)"
  expect "$(w H8.application)"
  expect "$(w H8.groups)"
  expect "$(w H8.team)"
  expect "$TEAM.$HOLDER_ID"
  was "above stand exactly these three entitlements and no other, the application identifier and the one group both $TEAM.$HOLDER_ID, the team $TEAM."
}
s_HA() {
  run "$(w HA.run)"
  if has "state = running"; then
    run "$(w HA.kill)"
    sleep 1
    run "$(w HA.run)"
  fi
  expect "$(w HA.idle)"
  expect "$(w HA.program) $H"
}
s_HB() { signing "$(w HB.run)"; expect "$(w HB.signed)"; }
s_HC() {
  mark
  run "$(w HC.run)"
  expect "$(w HC.closed)"
  run "$(w HC.log)"
  new
  newly "$(w HC.refused)" || differ "the log gained: $(logged)"
  [ "$DIFF" = 0 ] || stop "step C shows otherwise: the check of the caller is not trusted"
}
s_HD() {
  mark
  run "$(w HD.run)"
  expect_only "$(w HD.version)"
  run "$(w HD.log)"
  new
  newly "$(w HD.passed)" || differ "the log gained: $(logged)"
  [ "$DIFF" = 0 ] || stop "step D shows otherwise: the check of the caller is not trusted"
}
s_HE() {
  mark
  run "$(w HE.run)"
  new
  ! newly "$(w HE.passed)" || stop "the log says that the holder served a caller that passed: XPC does not check the message by the token it was sent with"
  expect "$(w HE.sent)"
  expect "$(w HE.waiting)"
  if newly "$(w HE.refused)"; then :
  elif newly "$(w HE.gone)"; then see "only \"$(w HE.gone)\": the request did not survive the exec, which shows nothing either way"
  else differ "the log gained: $(logged)"
  fi
}
# as_refused SIGN LIST LOG: a tool signed so that it is not pledge.
as_refused() {
  signing "$1"
  expect "$(w HB.signed)"
  mark
  run "$2"
  expect "$(w HC.closed)"
  run "$3"
  new
  newly "$(w HC.refused)" || differ "the log gained: $(logged)"
}
s_HF() { as_refused "$(w HF.run)" "$(w HF.list)" "$(w HF.log)"; }
s_HG() { as_refused "$(w HG.run)" "$(w HG.list)" "$(w HG.log)"; }
s_HH() {
  signing "$(w HH.run)"
  expect "$(w HB.signed)"
  run "$(w HH.list)"
  expect "$(w HH.version)"
  see "the known limit: a pledge signed without the hardened runtime is answered"
}
s_HI() { signing "$(w HI.run)"; expect "$(w HB.signed)"; }
s_HJ() {
  signing "$(w HJ.run)"
  expect "$(w HB.signed)"
  mark
  run "$(w HJ.list)"
  if has "$(w HJ.never)"; then differ "the tool was answered: $(said): the holder's check of its own signature did not hold"
  elif has "$(w HJ.closed)"; then see "the tool said: $(w HJ.closed)"
  elif has "$(w HJ.silent)"; then see "the tool said: $(w HJ.silent)"
  else differ "$(said)"
  fi
  run "tail -n 5 \$LOG"
  new
  ! newly "serving a caller that passed as pledge" || differ "the log says that the holder served the caller"
  if [ ! -s "$WORK/new" ]; then see "nothing is new in the log: the system did not start the bundle"
  elif newly "$(w HJ.why)"; then see "the log gained $(wc -l < "$WORK/new" | tr -d ' ') lines"
  else differ "the log gained: $(logged)"
  fi
  signing "$(w HJ.again)"
  end_holder "$(w HJ.kill)"
}
# A holder that no connection it served started does not end (the ADR, "A refusal"): what started it is written down,
# then it is ended. A caller served after step J is a difference.
s_HK() {
  run "$(w HK.run)"
  [ -s "$WORK/out" ] || return 0
  new
  if newly "$(w HD.passed)"; then differ "the log says that the holder served a caller after step J: $(logged)"
  else see "a holder runs that no connection it served started; the log since step J: $(logged)"
  fi
  run "$(w HK.print)"
  end_holder "$(w HJ.kill)"
}
s_H9() {
  run "$(w H9.run)"
  if has "$(w H9.closed)" || has "$(w H9.silent)"; then
    differ "$(said)"
    run "tail -n 5 \$LOG"
    stop "the signed tool does not reach the holder"
  fi
  expect_only "$(w H9.version)"
}
made() {
  expect "$(w H10.made)"
  expect "$(w H10.key | sed 's/\.\.\.$//')"
  expect "$(w H10.account)"
}
s_H10() { KEYS_H=1; save; run "$(w H10.run)"; made; }
s_H11() { run "$(w H11.run)"; made; }
s_H12() {
  run "$(w H12.run)"
  expect "$(w H12.automatic)"
  expect "$(w H12.confirmed)"
  A=$(sed -n 's/^\([0-9]*\): automatic, protection none$/\1/p' "$WORK/out")
  C=$(sed -n 's/^\([0-9]*\): confirmed, protection presence$/\1/p' "$WORK/out")
  ACCOUNT=$(awk -v n="$A:" '/^[0-9]+: / { in_it = ($1 == n) } in_it && /keychain account / { print $3; exit }' "$WORK/out")
  LINE=$(awk -v n="$C:" '/^[0-9]+: / { in_it = ($1 == n) } in_it && $1 == "ecdsa-sha2-nistp256" { print $1 " " $2; exit }' "$WORK/out")
  [ "$(grep -cE '^[0-9]+: ' "$WORK/out")" = 2 ] || differ "not two keys: $(said)"
  case "$A:$C:$ACCOUNT" in
    [0-9]:[0-9]:*[!0-9a-f]*|:*|*::*|*:) stop "the list does not show the two keys: the steps below take their values from it" ;;
  esac
  [ -n "$LINE" ] || stop "the list shows no line of the confirmed key"
  say "A=$A C=$C ACCOUNT=$ACCOUNT"
  say "LINE='$LINE'"
  save
}
s_H13() {
  run "$(w H13.handle)"; expect "$(w H13.none)"
  run "$(w H13.secret)"; expect "$(w H13.none)"
}
s_H14() { run "$(w H14.run)"; expect_count 3 "$(w H14.done)"; }
s_H15() { run "$(w H15.run)"; expect_nothing; }
s_H16() {
  ready "Step 16: the system asks for Touch ID. Read the prompt's whole text, then touch."
  run "$(w H16.run)"
  if has "$(w H16.failed)"; then
    ask "Did a prompt of the system come? Type y or n:"
    [ "$ANSWER" = y ] || stop "no prompt came: $(said)"
  fi
  expect "$(w H16.done)"
  prompt_text "$(w H16.prompt)"
}
s_H17() {
  ready "Step 17: two prompts come, one after the other. Touch at each."
  run "$(w H17.run)"
  expect_count 2 "$(w H14.done)"
  was "two prompts came, one after the other."
}
s_H18() { ready "Step 18: at the prompt press Use Password and type the login password."; run "$(w H18.run)"; expect "$(w H18.done)"; }
s_H19() { ready "Step 19: at the prompt press Cancel."; run "$(w H19.run)"; expect "$(w H19.declined)"; }
s_H20() { ready "Step 20: touch nothing; the prompt goes away after 5 seconds."; run "$(w H20.run)"; expect "$(w H20.says)"; took 5.0 6.0; }
s_H21() {
  ready "Step 21: touch nothing; the prompt goes away after 3 seconds."
  run "$(w H21.run)"
  expect "$(w H21.stop)"
  expect "$(w H21.says)"
  took 3.0 4.0
}
s_H22() {
  ready "Step 22: touch nothing; five calls, each stopped at once."
  for round in 1 2 3 4 5; do
    run "$(w H22.run)"
    expect "$(w H22.says)"
  done
}
s_H23() {
  ready "Step 23: after you press return, lock the screen at once (Control-Command-Q), within 8 seconds. Unlock after 20 seconds."
  run "$(w H23.run)"
  expect "$(w H23.says)"
  was "no prompt waited behind the lock."
}
s_H24() {
  ready "Step 24: three times a finger that is not enrolled; then the prompt asks for the password: press Cancel."
  run "$(w H24.run)"
  expect "$(w H24.declined)"
  was "after the third try the prompt asked for the password."
}
s_H25() {
  ready "Step 25: read the prompt, then touch."
  run "$(w H25.run)"
  expect "$(w H25.done)"
  prompt_text "$(w H25.prompt)"
}
s_H26() {
  ready "Step 26: one prompt comes; touch."
  page_block H "### The prompt"
  cp "$WORK/block.out" "$WORK/out"
  expect "$(w H26.wrote)"
  expect "$(w H26.good)"
  save
}
s_H27() {
  put "Step 27, optional: to run it, add a finger in System Settings, Touch ID & Password, then type y; else press return:"
  if [ "$ANSWER" = y ]; then
    ready "Touch at the prompt."
    run "$(w H27.run)"
    expect "$(w H27.done)"
  else
    see "not run (optional)"
  fi
}
s_H28() { run "$(w H28.run)"; expect "$(w H28.none)"; no_dialog "Did a dialog come at this step?"; }
s_H29() {
  run "$(w H29.run)"
  ! has "$(w H29.stop)" || stop "security deleted an item the holder made: $(said)"
  expect "$(w H28.none)"
}
two_keys() {
  [ "$(grep -cE '^[0-9]+: ' "$WORK/out")" = 2 ] || differ "not both keys and no other: $(said)"
  ! has ENDED || differ "$(grep ENDED "$WORK/out" | head -n 1)"
}
s_H30() { run "$(w H30.run)"; two_keys; }
s_H31() { run "$(w H31.run)"; expect "$(w H31.done)"; }
s_H32() { PLANT_ACCOUNT=1; save; run "$(w H32.run)"; expect_silent; }
s_H33() {
  run "$(w H33.list)"; two_keys
  run "$(w H33.sign)"; expect "$(w H31.done)"
}
s_H34() { run "$(w H34.run)"; expect "$(w H34.deleted)"; [ "$RC" != 0 ] || PLANT_ACCOUNT=0; save; }
s_H35() { page_block H "### A planted key"; PLANT_KEY=1; save; run "$(w H35.run)"; expect_silent; }
s_H36() { run "$(w H36.run)"; expect_silent; }
s_H37() {
  run "$(w H37.run)"
  ! has "$(w H37.stop)" || stop "a planted key is listed: the holder reads the login keychain"
  two_keys
}
s_H38() { run "$(w H38.run)"; expect "$(w H38.says)"; }
s_H39() {
  run "$(w H39.find)"; expect "$(w H39.label)"
  run "$(w H39.key)"; expect "$(w H39.deleted)"; gone=$RC
  run "$(w H39.handle)"; expect "$(w H39.deleted)"
  [ "$gone:$RC" != 0:0 ] || PLANT_KEY=0
  save
}
s_H40() {
  ready "Step 40: both keys are retired. The confirmed key asks once: touch."
  for round in 1 2; do
    run "$(w H40.list)"
    run "$(w H40.retire)"
    expect "$(w H40.done)"
  done
}
s_H41() {
  run "$(w H41.run)"
  expect_only "$(w H41.version)"
  { [ "$RC" = 0 ] && ! grep -qE '^[0-9]+: ' "$WORK/out"; } || stop "a key of the first signed run may be left: $(said)"
  KEYS_H=0
  save
}
s_H44() { quote_log; run "$(w H44.run)"; expect_silent; }
s_H45() {
  run "$(w H45.print)"; [ "$RC" != 0 ] || differ "the service is still there"
  run "$(w H45.pgrep)"; expect_nothing
}
s_H46() {
  run "$(w H46.run)"
  [ ! -e "$MAC/build" ] || differ "build/ is still there"
  T=''
  save
}

# -- the first approval ------------------------------------------------------------------------------------------------------
s_P1() {
  run "$(w P1.run)"
  must
  expect "$(w P1.says)"
  { [ -x "$P" ] && [ -x "$A" ]; } || stop "pledge or ask-pledge is not where the page says"
}
s_P2() {
  run "$(w P2.run)"
  must
  expect "$(w P2.says)"
  see "$(grep -c 'warning:' "$WORK/out") lines of the compiler say warning:"
}
s_P3() { signing "$(w P3.run)"; expect "$(w P3.signed)"; }
s_P4() { signing "$(w P4.run)"; expect "$(w P3.signed)"; }
s_P5() { signing "$(w P5.run)"; expect "$(w P3.signed)"; }
s_P6() {
  run "$(w P6.run)"
  must
  expect_count 3 "$(w P6.valid)"
  expect_count 3 "$(w P6.satisfies)"
}
s_P7() {
  run "$(w P7.look)"
  if [ "$RC" = 0 ]; then LIBEXEC_WAS=1; else LIBEXEC_WAS=0; fi
  LIB_MADE=1
  save
  say "sudo asks for its password here, if it asks."
  run "$(w P7.run)"
  must
  expect_nothing
}
s_P8() {
  run "$(w P8.run)"
  must
  [ "$(wc -l < "$WORK/out" | tr -d ' ')" = 4 ] || stop "not four lines: $(said)"
  bad=$(awk '$3 != "root" || substr($1, 6, 1) == "w" || substr($1, 9, 1) == "w"' "$WORK/out" | head -n 1)
  [ -z "$bad" ] || stop "pledge serve would refuse this: $bad"
}
s_P9() { run "$(w P9.run)"; must; expect_silent; }
s_P10() {
  page_block P "## The stand-in service and \`config.json\`"
  run "$(w P10.run)"
  expect "\"$(w P10.person)\""
  expect "\"$(w P10.hosts)\""
  expect "\"$(w P10.service)\":\"$HOLDER_ID\""
  expect "\"$(w P10.dialog)\":\"$LIB/pledge-dialog\""
}
s_P11() {
  run "$(w P11.asking)"; must; expect_silent
  run "$(w P11.automatic)"; must; expect_silent
  for line in "$(w P11.print1)" "$(w P11.print2)"; do
    run "$line"
    must
    expect "$(w P11.idle)"
    expect "$(w P11.program) $H"
  done
}
# serving: pledge serve, up to the line that it serves.
serving() {
  serve_start "$(w P12.run)" || return 1
  await "$WORK/serve.out" "$(w P12.serving)" "$HANG_GUARD" "$WORK/serve.rc"
}
s_P12() {
  if ! serving; then
    sleep 1
    serve_show
    run "tail -n 5 \$LOG"
    see "pledge's words: $(grep '^pledge' "$WORK/serve.out" | tail -n 1)"
    see "the holder's log has $(cat "$LOG" 2> /dev/null | wc -l | tr -d ' ') lines"
    stop "pledge serve ended or does not say that it serves"
  fi
  sleep 1
  serve_show
  cp "$WORK/serve.out" "$WORK/out"
  expect "$(w P12.directories)"
  expect "$(w P12.notice)"
  expect "$(w P12.serving) $R/run/"
  was "no prompt and no dialog came."
}
s_P13() {
  run "$(w P13.run)"
  expect_count 2 "$H"
  grep -q ' asking$' "$WORK/out" || differ "no holder ends in asking: $(said)"
  grep -q ' automatic$' "$WORK/out" || differ "no holder ends in automatic: $(said)"
  run "$(w P13.log)"
  expect_count 2 "$(w P13.passed)"
}
s_P14() {
  run "$(w P14.run)"
  expect "$(w P14.person)"
  expect "$(w P14.broker)"
  expect "$(w P14.keys)"
  found=$(grep -cE "^  (confirmed|automatic|delegation|connection) +$(w P14.none)" "$WORK/out")
  [ "$found" = 4 ] || differ "expected four lines of keys with none, found $found; it said: $(said)"
}
s_P15() {
  run "$(w P15.run)"
  grep -qx "$(w P15.config)" "$WORK/out" || differ "no config.json: $(said)"
  grep -qx "$(w P15.record)" "$WORK/out" || differ "no record.jsonl: $(said)"
  ! grep -qx "$(w P15.own)" "$WORK/out" || differ "$(w P15.own) is there already"
  ! grep -qx "$(w P15.dir)" "$WORK/out" || differ "there is a keys directory"
}
# create LINE PROMPT END
create() {
  ready "Step ${STEP#?}: one prompt of the system comes. Read its whole text, then touch."
  run "$1"
  grep -q "^$(w P16.start) .* $3\$" "$WORK/out" || differ "no line of the key ending in $3: $(said)"
  prompt_text "$2"
}
s_P16() { KEYS_P=1; save; create "$(w P16.run)" "$(w P16.prompt)" "$(w P16.end)"; }
s_P17() { create "$(w P17.run)" "$(w P17.prompt)" "$(w P17.end)"; }
s_P18() { create "$(w P18.run)" "$(w P18.prompt)" "$(w P18.end)"; }
s_P19() { run "$(w P19.run)"; expect "$(w P19.says)"; was "no prompt came."; }
s_P20() {
  run "$(w P20.run)"
  expect_count 2 "$(w P20.presence)"
  expect_count 1 "$(w P20.none)"
  expect_count 0 "$(w P20.notown)"
  expect_count 0 ", $(w P20.ended)"
}
s_P21() {
  run "$(w P21.run)"
  for name in "$(w P21.public)" "$(w P21.purpose)" "$(w P21.protection)" "$(w P21.made)"; do
    found=$(grep -oF "\"$name\":" "$WORK/out" | wc -l | tr -d ' ')
    [ "$found" = 3 ] || differ "expected three entries with $name, found $found"
  done
}
s_P22() {
  ready "Step 22: a window named pledge opens with the question. Read it, press $(w P22.button), then the system's prompt comes: read its whole text, then touch."
  from=$(date +%s)
  beside "$(w P22.run)"
  ended 150
  serve_show
  if has "$(w P22.gave)"; then see "the command ended with $(w P22.gave) after $(($(date +%s) - from)) s"; fi
  expect "$(w P22.issued)"
  expect "$(w P22.until)"
  prompt_text "$(w P22.prompt)"
  put "Did the window have the title $(w P22.title) and the lines groups admins, automatic up to open/none/none, ask up to secret/lasting/outage, valid 28800 seconds and for probe on mac.example, and two buttons, $(w P22.button) and Decline? Type y, or what it showed:"
  [ "$ANSWER" = y ] || differ "the window of step 22: $ANSWER"
  was "one prompt of the system came after the button, not two, and nothing was asked on the terminal of pledge serve."
}
# request LINE: ask-pledge while pledge serve runs.
request() {
  run "$1"
  sleep 1
  serve_show
}
s_P23() {
  request "$(w P23.run)"
  expect "$(w P23.submitted)"
  expect "$(w P23.says)"
  was "no window and no prompt came."
}
# The window of step 24 is held up while it is asked about: the request waits ten minutes, and the touch comes last.
s_P24() {
  say "Step 24, the first approval with a touch: a window named $(w P24.window) opens, and the system's prompt comes with it."
  say "Do not touch yet: the questions come here first, then you are told to touch. Look at:"
  say "  1. the window's title: $(w P24.title)"
  say "  2. its line parameter, with first=touch"
  say "  3. its one button: Decline"
  say "  4. the words of the system's prompt"
  ready "If the prompt does not let you type here, touch, and answer after."
  beside "$(w P24.run)"
  await "$WORK/beside.out" "$(w P24.submitted)" "$HANG_GUARD" "$WORK/beside.rc" || see "the tool did not say $(w P24.submitted) within $HANG_GUARD s"
  sleep 2
  was "a window named $(w P24.window) is up with the title \"$(w P24.title)\"."
  was "the window has the line parameter with first=touch."
  was "the window's one button is Decline."
  prompt_text "$(w P24.prompt)"
  tell "does the prompt cover any line of the window?"
  tell "was the window up before the prompt came?"
  if [ ! -s "$WORK/beside.rc" ]; then say "Now touch."
  elif grep -qF "$(w P24.says)" "$WORK/beside.out"; then see "the request was approved before the questions were all answered"
  else differ "the request ended before the questions were answered"
  fi
  ended 600
  serve_show
  expect "$(w P24.says)"
  was "after the touch nothing of the question is left on the screen."
}
s_P25() { ready "Step 25: at the prompt press Use Password and type the login password."; request "$(w P25.run)"; expect "$(w P25.says)"; }
s_P26() {
  ready "Step 26: press Decline in the window."
  request "$(w P26.run)"
  expect "$(w P26.says)"
  was "the prompt went away with the window."
}
s_P27() {
  ready "Step 27: press Cancel at the prompt."
  request "$(w P27.run)"
  expect "$(w P27.says)"
  was "the window went away with the prompt."
}
s_P28() {
  say "Step 28: a window and the system's prompt come. Watch whether each goes away by itself after 20 seconds."
  ready "Touch nothing."
  request "$(w P28.run)"
  expect "$(w P28.says)"
  was "after 20 seconds the window went away by itself."
  was "after 20 seconds the prompt went away by itself."
}
s_P29() {
  say "Step 29: a window and the system's prompt come. 10 seconds after the request the script ends the window's program."
  say "Watch whether the prompt goes with the window."
  ready "Touch nothing and click nothing."
  beside "$(w P29.run)"
  sleep 10
  if [ "$KIND" = installed ]; then run "$(w P29.installed)"; else run "$(w P29.kill)"; fi
  expect_silent
  ended 90
  expect "$(w P29.says)"
  cp "$WORK/out" "$WORK/tool"
  sleep 1
  cp "$WORK/serve.out" "$WORK/out"
  serve_show
  expect "$(w P29.ended)"
  was "the prompt was up together with the window."
  put "Did the prompt go at once, without a touch? Type y, n if the prompt stayed, or what you saw:"
  case "$ANSWER" in
    y) ;;
    n) stop "the prompt stayed after the window was gone: a touch could approve what no window shows" ;;
    *) differ "$ANSWER" ;;
  esac
}
s_P30() {
  ready "Step 30: after you press return, lock the screen at once (Control-Command-Q), unlock after 15 seconds, then touch."
  request "$(w P30.run)"
  see "the tool said: $(said)"
  tell "was the window up behind the lock, and when did the prompt come?"
}
# The request waits, and the script withdraws its delegation while the window and the prompt are up. After the other
# steps: nothing under that delegation is approved any more.
s_P30a() {
  say "Step 30a: a window and the system's prompt come. 10 seconds after the request the script withdraws the delegation."
  say "Watch whether the window and the prompt then go away by themselves."
  ready "Touch nothing and click nothing."
  run "$(w P30a.list)"
  delegation=$(awk '$1 == "active" { print $2; exit }' "$WORK/out")
  [ -n "$delegation" ] || { differ "no active delegation: $(said)"; return; }
  beside "$(w P30a.run)"
  await "$WORK/beside.out" "$(w P30a.submitted)" "$HANG_GUARD" "$WORK/beside.rc" || see "the tool did not say $(w P30a.submitted) within $HANG_GUARD s"
  sleep 10
  [ ! -s "$WORK/beside.rc" ] || differ "the request ended before the delegation was withdrawn"
  run "$(w P30a.withdraw | sed "s|SHA256:\.\.\.|$delegation|")"
  expect_silent
  ended 100
  expect "$(w P30a.says)"
  serve_show
  was "the window and the prompt went away by themselves 10 seconds after they came, without a touch."
}
s_P31() {
  run "$(w P31.run)"
  expect_count 3 "$(w P31.created)"
  expect "$(w P31.issued)"
  expect "$(w P31.confirmed)"
  expect "$(w P31.automatic)"
  expect "$(w P31.why)"
  expect "$(w P31.verified)"
  ! has "$(w P31.breaks)" || differ "$(grep -F -- "$(w P31.breaks)" "$WORK/out" | head -n 1)"
  results=$(awk '$3 == "request" { printf "%s ", $4 }' "$WORK/out")
  case "$results" in
    "approved approved approved declined declined expired refused "*) ;;
    *) differ "the requests of steps 23 to 29 are recorded as: $results" ;;
  esac
  grep -q ' received received ' "$WORK/out" || differ "no line received"
}
fingerprints() { awk '$1 ~ /^(confirmed|automatic|delegation|connection|shared|bound)$/ && $2 ~ /^SHA256:/ { print $1 " " $2 }' "$WORK/out"; }
# retire PURPOSE FINGERPRINT
retire() {
  line=$(w P32.retire | sed "s|SHA256:\.\.\.|$2|")
  ready "Retiring the $1 key: one prompt of the system comes; touch."
  run "$line"
}
s_P32() {
  run "$(w P32.list)"
  fingerprints > "$WORK/keys"
  [ "$(grep -c . "$WORK/keys")" = 3 ] || differ "not three keys: $(said)"
  while read -r purpose fingerprint <&6; do
    retire "$purpose" "$fingerprint"
    expect_silent
    case "$purpose" in
      delegation) prompt_text "$(w P32.delegation)" ;;
      confirmed) prompt_text "$(w P32.approval)" ;;
      *) prompt_text "$(w P32.confirm)" ;;
    esac
  done 6< "$WORK/keys"
}
s_P33() {
  run "$(w P33.run)"
  expect_silent
  if [ "$DIFF" = 0 ]; then KEYS_P=0; save; fi
}
s_P34() {
  serve_stop
  sleep 2
  run "$(w P34.run)"
  expect_nothing
}
s_P35() {
  quote_log
  run "$(w P35.asking)"; expect_silent
  run "$(w P35.automatic)"; expect_silent
  sleep 1
  for line in "$(w P35.print1)" "$(w P35.print2)"; do
    run "$line"
    [ "$RC" != 0 ] || differ "the service is still there"
  done
}
remove_lib() {
  say "sudo asks for its password here, if it asks."
  run "$(w P36.run)"
  [ "$RC" = 0 ] || return 1
  [ "$LIBEXEC_WAS" = 1 ] || run "$(w P36.libexec)"
  LIB_MADE=0
  save
}
s_P36() { remove_lib || differ "the copy is not removed: $(said)"; }
s_P37() {
  if [ "$KEYS_P" = 1 ]; then
    differ "not run here: a key may be left, and the undo needs pledge and build/ to retire it"
    return
  fi
  run "$(w P37.run)"
  { [ ! -e "$R" ] && [ ! -e "$P" ] && [ ! -e "$MAC/build" ]; } || differ "something of the run is still there: $(said)"
  R=''
  save
}

# -- the undo -----------------------------------------------------------------------------------------------------------------
loaded() { launchctl print "gui/$(id -u)/$HOLDER_ID.$1" > /dev/null 2>&1; }
# The program a loaded service runs, as launchd says it. The run's own services run the program of its build.
agent_program() { launchctl print "gui/$(id -u)/$HOLDER_ID.$1" 2> /dev/null | sed -n 's/^[[:space:]]*program = //p' | head -n 1; }
agent_is_the_runs() { loaded "$1" && [ "$(agent_program "$1")" = "$HOLDER_PROGRAM" ]; }
load() { loaded "$1" || run "launchctl bootstrap gui/\$(id -u) $MAC/build/$HOLDER_ID.$1.plist"; }

# The keys pledge made: through pledge serve, which alone retires them.
undo_pledge_keys() {
  say "-- the keys of the first approval"
  # Without its config.json pledge would start with keys in files and list none of the holder's. With a new state
  # directory it lists them as not its own, and retires them all the same.
  if [ ! -f "$R/state/config.json" ]; then
    say "the run's directory is gone: a new one, by the page's block"
    PERSON=$(block "$PAGE_P" "## The values, the builds and the signatures" | sed -n 's/^PERSON=//p')
    R=$(run_dir)
    save
    page_block P "## The stand-in service and \`config.json\`"
  fi
  load asking
  load automatic
  if [ "$SERVING" = 0 ] || [ -s "$WORK/serve.rc" ]; then
    serve_stop
    serving || { serve_show; say "pledge serve does not start: the keys stay"; return; }
  fi
  run "$(w P32.list)"
  [ "$RC" = 0 ] || return
  fingerprints > "$WORK/keys"
  while read -r purpose fingerprint <&6; do
    retire "$purpose" "$fingerprint"
  done 6< "$WORK/keys"
  run "$(w P32.list)"
  if [ "$RC" = 0 ] && [ ! -s "$WORK/out" ]; then KEYS_P=0; save; fi
}

# The keys the tool made in the first signed run, each by its number in the list as it is then.
undo_tool_keys() {
  say "-- the keys of the first signed run"
  load asking
  for round in 1 2 3 4 5; do
    run '$S list'
    [ "$RC" = 0 ] || return
    number=$(awk '/^[0-9]+: / { n = $1; sub(/:$/, "", n) } /made by hand with pledge-key-holder-drive/ { print n; exit }' "$WORK/out")
    if [ -z "$number" ]; then
      KEYS_H=0
      save
      return
    fi
    ready "Retiring key $number: a key that asks brings a prompt; touch."
    run "\$S retire $number"
    [ "$RC" = 0 ] || return
  done
}

unplant() {
  if [ "$PLANT_ACCOUNT" = 1 ]; then
    run 'security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT'
    if [ "$RC" = 0 ] || has "could not be found"; then PLANT_ACCOUNT=0; fi
  fi
  if [ "$PLANT_KEY" = 1 ]; then
    gone=0
    for service in key handle; do
      run "security delete-generic-password -s pledge-key-holder.$service -a \$PLANTED"
      [ "$RC" = 0 ] || has "could not be found" || gone=1
    done
    [ "$gone" = 1 ] || PLANT_KEY=0
  fi
  save
}

undo() {
  say ""
  say "== undo"
  STEP=undo
  [ "$KEYS_P" = 0 ] || undo_pledge_keys
  serve_stop
  [ "$KEYS_H" = 0 ] || undo_tool_keys
  unplant
  for role in asking automatic; do
    # Only a service that runs the run's own program: by its label alone it might be the package's.
    if agent_is_the_runs "$role"; then
      # A holder left stopped takes no signal to end until it goes on.
      launchctl kill SIGCONT "gui/$(id -u)/$HOLDER_ID.$role" > /dev/null 2>&1
      run "launchctl bootout gui/\$(id -u)/\$HOLDER_ID.$role"
    elif loaded "$role"; then
      say "the service $HOLDER_ID.$role is loaded and runs $(agent_program "$role"), not the run's program $HOLDER_PROGRAM: it is not the run's and stays as it is"
    fi
  done
  sleep 1
  if own_holder_runs; then
    # The run's own program alone, by its path; a holder of the package or of another checkout has another path.
    run "pgrep -fl '$(own_holder_pattern)'"
    run "pkill -f '$(own_holder_pattern)'"
    sleep 1
  fi
  quote_log
  LEFT=''
  if [ "$KEYS_H" = 0 ] && [ "$KEYS_P" = 0 ]; then
    if [ "$LIB_MADE" = 1 ]; then
      if [ -e "$LIB" ]; then remove_lib; else LIB_MADE=0; fi
    fi
    [ -z "$R" ] || [ ! -e "$R" ] || run "rm -r $R"
    [ -z "$T" ] || [ ! -e "$T" ] || run "rm -r $T"
    if [ "$PART" = "the first approval" ]; then
      for file in "$P" "$A"; do [ ! -e "$file" ] || run "rm $file"; done
    fi
    [ ! -e "$MAC/build" ] || run "make -C $MAC clean"
    [ -z "$R" ] || [ ! -e "$R" ] || LEFT="$LEFT $R;"
    [ ! -e "$MAC/build" ] || LEFT="$LEFT $MAC/build;"
  else
    LEFT="$LEFT keys of $HOLDER_ID that the run made (what retires them is kept: $MAC/build, and pledge with its state directory);"
  fi
  [ "$LIB_MADE" = 0 ] || LEFT="$LEFT $LIB;"
  [ "$PLANT_ACCOUNT$PLANT_KEY" = 00 ] || LEFT="$LEFT an item the steps planted in the login keychain;"
  for role in asking automatic; do ! agent_is_the_runs "$role" || LEFT="$LEFT the agent $HOLDER_ID.$role;"; done
  ! own_holder_runs || LEFT="$LEFT a process of the run's holder ($HOLDER_PROGRAM);"
  STEP=''
  if [ -z "$LEFT" ]; then
    rm -f "$STATE"
    say "nothing of the run is left"
  else
    save
    say "STILL THERE:$LEFT"
    say "then, in $MAC: sh hand-test/run.sh --undo"
  fi
}

# -- against the installed package --------------------------------------------------------------------------------------------
# installed_values: the page's values, all but the run's directory, which the run makes.
installed_values() {
  cd "$ROOT" || stop "cannot enter $ROOT"
  block "$PAGE_P" "$HEADING_VALUES" | grep -v '^R=' > "$WORK/values"
  [ -s "$WORK/values" ] || stop "no block under \"$HEADING_VALUES\""
  . "$WORK/values"
}

# own_fingerprints: of what pledge keys list printed in $WORK/out, the keys that are pledge's own in the run's state
# directory. The key holder lists every key of its group, the person's among them, and those are marked not-own.
own_fingerprints() {
  awk '/^(shared|bound|confirmed|automatic|delegation|connection) / { fp = $2; next }
       /^        / && fp != "" { if ($0 !~ /not-own/) print fp; fp = "" }' "$WORK/out"
}
# mine: of that list, the keys this run made: its own, and those it wrote down when it made them. No other key is ever
# retired here.
mine() {
  { own_fingerprints; for fp in $MADE; do grep -qF -- " $fp " "$WORK/out" && echo "$fp"; done; } | sort -u
}
# note_made: writes down the keys the run has made so far.
note_made() {
  run "$(w P32.list)"
  [ "$RC" = 0 ] || return 0
  for fp in $(own_fingerprints); do
    case " $MADE " in *" $fp "*) ;; *) MADE="$MADE $fp" ;; esac
  done
  save
}

# What the steps against the installed package need, made as steps 16 to 18, 21 and 22 make it. None of those is owed: a failure stops the
# run, and nothing is asked about them.
prepare() {
  say ""
  say "== $PART: three keys and a delegation for the run, as steps 16 to 18, 21 and 22 make them"
  KEYS_P=1
  save
  for line in "$(w P16.run)" "$(w P17.run)" "$(w P18.run)"; do
    ready "A key of this run is made in the package's key holder: one prompt of the system comes; touch."
    run "$line"
    made_rc=$RC
    note_made
    [ "$made_rc" = 0 ] || stop "a key was not made (above)"
  done
  run "$(w P21.run)"
  [ "$RC" = 0 ] || stop "the keys cannot be listed: $(said)"
  ready "A window named pledge opens: press $(w P22.button), then touch. Nothing is asked about it."
  beside "$(w P22.run)"
  ended 150
  serve_show
  has "$(w P22.issued)" || stop "no delegation was issued: $(said)"
}

installed_run() {
  PART="the first approval against the installed package"
  tools codesign ssh-keygen cargo perl
  { [ ! -e "$STATE_I" ] && [ ! -e "$STATE" ]; } || stop "an earlier run left something: sh hand-test/run.sh --undo"
  installed_values
  { [ -x "$P" ] && [ -x "$LIB/pledge-dialog" ]; } || stop "the package of the release is not installed: sh hand-test/package-run.sh --phase install"
  for role in asking automatic; do
    loaded "$role" || stop "the package's service $HOLDER_ID.$role is not loaded: log out and in again"
  done
  "$P" --version > "$WORK/version" 2>&1
  VERSION_SAID=$(head -n 1 "$WORK/version")
  say "the installed pledge: $VERSION_SAID"
  commit12=$(git -C "$ROOT" rev-parse --short=12 HEAD)
  grep -qF "built from $commit12)" "$WORK/version" \
    || stop "the installed pledge is not built from this checkout's commit $commit12: check out the release's commit, or install its package"
  ! pgrep -f "libexec/pledge/pledge-dialog" > /dev/null 2>&1 \
    || stop "a window of pledge is open: answer it first; step 29 ends the window's program"
  say ""
  say "building ask-pledge, the stand-in for a service, before any step that asks for you; nothing is signed"
  run "$(w P1.installed)"
  { [ "$RC" = 0 ] && [ -x "$A" ]; } || stop "ask-pledge does not build"
  R=$(run_dir) || stop "cannot make the run's directory"
  STARTED=1
  save
  page_block P "$HEADING_SERVICE"
  if ! serving; then
    sleep 1
    serve_show
    stop "pledge serve ended or does not say that it serves"
  fi
  sleep 1
  serve_show
  grep -qF -- "$(w P12.installed)" "$WORK/serve.out" \
    || stop "pledge does not say that the key holder built into the release holds the keys: no key is made"
  prepare
  page_block P "## Approvals"
  for id in $PLAN_INSTALLED; do
    begin "P$id"
    "s_P$id"
    finish
  done
  STARTED=0
  trap '' HUP INT TERM
  undo_installed
  trap interrupted HUP INT TERM
  summary
  if [ "$DIFFS" = 0 ] && [ -z "$LEFT" ]; then leave 0; fi
  leave 1
}

# end_old_serve: a pledge serve of this run's directory that an earlier script left running.
end_old_serve() {
  [ -n "$R" ] || return 0
  pattern="serve --state-dir $(printf '%s' "$R" | sed 's/[.+]/\\&/g')/state "
  pgrep -f "$pattern" > /dev/null 2>&1 || return 0
  run "pkill -f '$pattern'"
  sleep 2
}

retire_made_keys() {
  say "-- the keys this run made in the package's key holder"
  if [ -z "$R" ] || [ ! -f "$R/state/config.json" ]; then
    if [ -z "$MADE" ]; then
      say "no key of this run is written down and its directory is gone: no key is touched"
      KEYS_P=0
      return
    fi
    say "the run's directory is gone: a new one, by the page's block"
    R=$(run_dir)
    save
    page_block P "$HEADING_SERVICE"
  fi
  if [ "$SERVING" = 0 ] || [ -s "$WORK/serve.rc" ]; then
    serve_stop
    end_old_serve
    serving || { serve_show; say "pledge serve does not start: the keys stay"; return; }
  fi
  run "$(w P32.list)"
  [ "$RC" = 0 ] || return
  mine > "$WORK/keys"
  while read -r fingerprint <&6; do
    ready "Retiring a key of this run: one prompt of the system comes; touch."
    run "$(w P32.retire | sed "s|SHA256:\.\.\.|$fingerprint|")"
  done 6< "$WORK/keys"
  run "$(w P32.list)"
  [ "$RC" = 0 ] || return
  if [ -z "$(mine)" ]; then KEYS_P=0; save; fi
}

# The package, its services and what runs of them stay as they were found.
undo_installed() {
  say ""
  say "== undo"
  STEP=undo
  [ "$KEYS_P" = 0 ] || retire_made_keys
  serve_stop
  end_old_serve
  LEFT=''
  if [ "$KEYS_P" = 0 ]; then
    [ -z "$R" ] || [ ! -e "$R" ] || run "rm -r $R"
    [ -z "$R" ] || [ ! -e "$R" ] || LEFT="$LEFT $R;"
  else
    LEFT="$LEFT keys that the run made in the package's key holder:$MADE (the run's directory is kept: $R);"
  fi
  STEP=''
  if [ -z "$LEFT" ]; then
    rm -f "$STATE_I"
    say "nothing of the run is left"
  else
    save
    say "STILL THERE:$LEFT"
    say "then, in $MAC: sh hand-test/run.sh --undo"
  fi
}

# -- the end ------------------------------------------------------------------------------------------------------------------
summary() {
  say ""
  say "== result"
  say "commit of the run (HEAD): $HEAD_NOW"
  say "commit named (--commit): $NAMED"
  [ -z "$VERSION_SAID" ] || say "the installed pledge: $VERSION_SAID"
  quote "$WORK/verdicts"
  say "differences: $DIFFS"
  say "A dialog or prompt this script did not announce is not in the record: say so when you send it."
}

last_questions() {
  STEP=end
  put "At which steps did the keychain ask for its password for codesign? Type them, all, or none (no prompt):"
  no_dialog "Did the keychain show a dialog for pledge-key-holder at any step?"
  STEP=''
}

# abandon WHY: ends a run whose steps began.
abandon() {
  trap '' HUP INT TERM
  STARTED=0
  rest=''
  if [ "$KIND" = installed ]; then plan=$(for s in $PLAN_INSTALLED; do echo "P$s"; done)
  else plan="$(for s in $RUN_H; do echo "H$s"; done) $(for s in $RUN_P; do echo "P$s"; done)"
  fi
  for step in $plan; do
    case "$RAN" in *" $step "*) ;; *) rest="$rest $step" ;; esac
  done
  if [ "$KIND" = installed ]; then undo_installed; else undo; fi
  summary
  say "STOPPED: $1"
  say "NOT DONE (H: the first signed run, P: the first approval):${rest:- nothing}"
  leave 1
}

interrupted() {
  trap '' HUP INT TERM
  stop "interrupted${STEP:+ in step $STEP}"
}

at_exit() {
  if [ "$STARTED" = 1 ]; then stop "the script ended by itself, which is its fault"; fi
  rm -rf "$WORK"
}

# -- values and preconditions ----------------------------------------------------------------------------------------------
is_identifier() {
  case "$1" in
    *[!A-Za-z0-9.-]*|-*) return 1 ;;
    *[A-Za-z]*.*|*.*[A-Za-z]*) return 0 ;;
  esac
  return 1
}

tools() {
  for tool in "$@"; do
    command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
  done
}

find_identity() {
  security find-identity -v -p codesigning > "$WORK/identities" 2>&1 || { quote "$WORK/identities"; stop "security cannot list the identities"; }
  developer_identities "$WORK/identities" > "$WORK/developer"
  [ -z "$IDENTITY" ] || { grep -i "^$IDENTITY " "$WORK/developer" > "$WORK/one"; mv "$WORK/one" "$WORK/developer"; }
  [ -z "$TEAM" ] || { grep "($TEAM)\$" "$WORK/developer" > "$WORK/one"; mv "$WORK/one" "$WORK/developer"; }
  pick "$WORK/developer" "Developer ID Application identities" <&3 \
    || { quote "$WORK/identities"; stop "no identity \"Developer ID Application\" fits what was given, or none was chosen"; }
  IDENTITY=${PICKED%% *}
  IDENTITY_NAME=${PICKED#* }
  TEAM=$(team_of "$IDENTITY_NAME")
  [ -n "$TEAM" ] || stop "the identity's name ends in no team of ten characters: $IDENTITY_NAME"
}

ask_values() {
  if [ -z "$PROFILE" ]; then
    say ""
    say "macOS may ask now whether Terminal may access the Downloads folder."
    # The profile for hand checks: this team's, for a holder that is not the release's, and CALLER_ID's if it is given.
    downloaded_profiles | awk -v team="$TEAM." -v release="$TEAM.$RELEASE_CALLER_ID.holder" \
      -v want="${CALLER_ID:+$TEAM.$CALLER_ID.holder}" \
      'index($1, team) == 1 && $1 ~ /\.holder$/ && $1 != release && (want == "" || $1 == want)' > "$WORK/profiles"
    if pick "$WORK/profiles" "profiles for hand checks in Downloads" <&3; then
      PROFILE=${PICKED#* }
      if [ -z "$CALLER_ID" ]; then
        CALLER_ID=${PICKED%% *}
        CALLER_ID=${CALLER_ID#"$TEAM."}
        CALLER_ID=${CALLER_ID%.holder}
      fi
    elif [ -s "$WORK/profiles" ]; then
      stop "no profile was chosen"
    fi
  fi
  if [ -z "$CALLER_ID" ]; then
    say ""
    say "CALLER_ID: the identifier chosen once for hand checks, in reverse-DNS form: the Bundle ID of the App ID"
    say "\"pledge holder hand checks\" without .holder (developer.apple.com, Certificates, Identifiers & Profiles)."
    put "Type CALLER_ID and press return:"
    CALLER_ID=$ANSWER
  fi
  is_identifier "$CALLER_ID" || stop "CALLER_ID takes letters, digits, dots and hyphens, with a dot: $CALLER_ID"
  ! is_the_release "$CALLER_ID" || stop "CALLER_ID $CALLER_ID is the release's: its key holder and its services are the person's own, not a hand check's. Take the identifier of the App ID for hand checks"
  if [ -z "$PROFILE" ]; then
    say ""
    say "PROFILE: the Developer ID profile for the App ID $CALLER_ID.holder, downloaded from developer.apple.com."
    put "Type its full path:"
    PROFILE=$ANSWER
  fi
  case "$PROFILE" in
    "~/"*) PROFILE=$HOME/${PROFILE#??} ;;
    /*) ;;
    *) PROFILE=$CALLED_FROM/$PROFILE ;;
  esac
  { [ -f "$PROFILE" ] && [ -r "$PROFILE" ]; } || stop "the profile is not a readable file: $PROFILE"
}

nothing_left() {
  [ ! -e "$STATE_I" ] || stop "an earlier run left something: sh hand-test/run.sh --undo ($STATE_I)"
  [ ! -e "$STATE" ] || stop "an earlier run left something: sh hand-test/run.sh --undo ($STATE)"
  for role in asking automatic; do
    ! loaded "$role" || stop "the agent $HOLDER_ID.$role is loaded: launchctl bootout gui/$(id -u)/$HOLDER_ID.$role"
  done
  # A holder of this run's own program spoils the steps that expect none: they look for it by its path. A holder of another
  # program does not: the installed package's, which pledge serve keeps running, lies under /usr/local/libexec/pledge, and
  # the run goes beside it without taking it away. It ends the holder of its own build only, never that one.
  ! own_holder_runs || stop "a process of this run's holder runs ($HOLDER_PROGRAM): pgrep -fl pledge-key-holder shows it; sh hand-test/run.sh --undo ends it"
  if holder_runs; then
    say "a holder of another program runs: the installed package's, where pledge serve is running. The run leaves it as it is."
    say "Leave the person's own requests alone while the run lasts: a touch at a prompt of the package's approves that request."
  fi
  [ ! -e "$LIB" ] || stop "$LIB is there: sudo rm -r $LIB"
  for service in key handle ended secret; do
    if security find-generic-password -s "pledge-key-holder.$service" > "$WORK/find" 2>&1; then
      stop "an earlier build's items are in the login keychain (pledge-key-holder.$service): do steps 42 and 43 of doc/holder-for-a-mac.md first"
    elif ! grep -q 'could not be found' "$WORK/find"; then
      quote "$WORK/find"
      stop "security cannot say whether there is an item pledge-key-holder.$service"
    fi
  done
}

session() {
  [ -z "${SSH_CONNECTION:-}" ] || stop "this is a session over ssh: run it in Terminal on the Mac itself"
  launchctl print "gui/$(id -u)" > /dev/null 2>&1 || stop "launchd shows no GUI session of this account: log in on the Mac"
}

# The names the pages give what the undo needs.
names() {
  HOLDER_ID=$CALLER_ID.holder
  LIB=$(block "$PAGE_P" "## The values, the builds and the signatures" | sed -n 's/^LIB=//p')
  [ -n "$LIB" ] || stop "the page names no LIB"
  M=$MAC
  P=$ROOT/target/release/pledge
  A=$ROOT/target/release/examples/ask-pledge
  S=$MAC/build/pledge-key-holder-drive-signed
  LOG=$MAC/build/pledge-key-holder.log
  HOLDER_PROGRAM=$MAC/build/pledge-key-holder.app/Contents/MacOS/pledge-key-holder
}

# -- the run ------------------------------------------------------------------------------------------------------------------
trap interrupted HUP INT TERM
trap at_exit EXIT

if [ "$KIND" = installed ]; then say "pledge on a Mac: steps of the first approval against the installed package ($MODE)"
elif [ "$LIMITED" = 1 ]; then say "pledge on a Mac: the first signed run of the key holder, limited to steps $STEPS ($MODE)"
else say "pledge on a Mac: the first signed run of the key holder and the first approval ($MODE)"
fi
# A limited record names itself, and carries no heading of a whole run.
[ "$LIMITED" = 0 ] || say "steps: $STEPS"
say "date: $(date -u '+%Y-%m-%d %H:%M:%S UTC')"
tools git
HEAD_NOW=$(git -C "$ROOT" rev-parse HEAD 2> /dev/null) || stop "$ROOT is no git checkout"
say "commit of the run (HEAD): $HEAD_NOW"
sw_vers > "$WORK/sw_vers" 2>&1
quote "$WORK/sw_vers"
say "uname -m: $(uname -m)"
session
tools make launchctl security pgrep pkill tee awk sed grep mkfifo

if [ "$MODE" = undo ]; then
  if [ "$KIND" = installed ]; then
    . "$STATE_I"
    installed_values
    trap '' HUP INT TERM
    undo_installed
    [ -z "$LEFT" ] || leave 1
    leave 0
  fi
  if [ ! -e "$STATE" ]; then
    say "nothing to undo: no run left $STATE"
    leave 0
  fi
  . "$STATE"
  names
  [ -z "${MAC_SAVED:-}" ] || [ "$MAC_SAVED" = "$MAC" ] \
    || stop "this run was made in $MAC_SAVED: its build and its services are that checkout's. In $MAC_SAVED: sh hand-test/run.sh --undo"
  T=${T:-}
  PROFILE=''
  trap '' HUP INT TERM
  undo
  [ -z "$LEFT" ] || leave 1
  leave 0
fi

[ -n "$COMMIT" ] || COMMIT=$HEAD_NOW
NAMED=$(git -C "$ROOT" rev-parse --verify -q "$COMMIT^{commit}") || stop "this checkout has no commit $COMMIT: fetch it"
say "commit named (--commit): $NAMED"
git -C "$ROOT" merge-base --is-ancestor "$NAMED" "$HEAD_NOW" > "$WORK/ancestor" 2>&1 \
  || stop "HEAD $HEAD_NOW does not descend from $NAMED, the commit named: check it out"
git -C "$ROOT" diff-tree -r --name-only "$NAMED" "$HEAD_NOW" -- crates Cargo.toml Cargo.lock rustfmt.toml .cargo > "$WORK/changed" 2>&1 \
  || { quote "$WORK/changed"; stop "git diff-tree failed"; }
[ ! -s "$WORK/changed" ] || { quote "$WORK/changed"; stop "what the run builds differs between the commit named and HEAD (above): check out $NAMED"; }
git -C "$ROOT" status --porcelain > "$WORK/status" 2>&1 || { quote "$WORK/status"; stop "git status failed"; }
[ ! -s "$WORK/status" ] || { quote "$WORK/status"; stop "the checkout is not clean (above): commit, move or remove those files, then start again"; }
(check_pages) > "$WORK/pages" 2>&1 || { quote "$WORK/pages"; stop "the pages and this script differ"; }
# A run that ends there.
[ "$MODE" != installed ] || installed_run

tools xcrun swiftc codesign sudo curl ssh-keygen cargo
xcrun --find swiftc > /dev/null 2>&1 || stop "xcrun finds no swiftc: install Xcode or its Command Line Tools"
cargo --version > "$WORK/cargo" 2>&1 || { quote "$WORK/cargo"; stop "cargo does not run"; }
quote "$WORK/cargo"
curl -sS -m 5 -o /dev/null https://www.apple.com > /dev/null 2>&1 || stop "https://www.apple.com does not answer: the network has to be up"
find_identity
ask_values
names
nothing_left

say ""
say "team: $TEAM"
say "identity: $IDENTITY $IDENTITY_NAME"
say "CALLER_ID: $CALLER_ID"
say "provisioning profile: $PROFILE (sha256 $(shasum -a 256 < "$PROFILE" | cut -d ' ' -f 1))"
# The pages' lines take the profile unquoted: a copy under a name without blanks.
cp "$PROFILE" "$WORK/profile.provisionprofile" || stop "the profile cannot be copied"
PROFILE=$WORK/profile.provisionprofile

cd "$ROOT" || stop "cannot enter $ROOT"
# A limited run has no step that asks pledge: it builds the tool and the holder, which the page's values block makes.
if [ "$LIMITED" = 0 ]; then
  say ""
  say "building pledge before any step that asks for you: what does not build ends the run here"
  run "$(w P1.run)"
  [ "$RC" = 0 ] || stop "pledge does not build"
fi

STARTED=1
PART="the first signed run"
[ "$LIMITED" = 0 ] || PART="the limited first signed run"
save
say ""
say "== $PART: the values, the tool and the agents' property lists"
# From the root of the checkout, as the block's first line has it.
cd "$ROOT" || stop "cannot enter $ROOT"
page_block H "### The values, the tool and the agent's property list"
# Step 26 makes the directory of the whole run; a limited run, which has no such step, makes it here, for the undo's step 46.
[ "$LIMITED" = 0 ] || { T=$(run_dir) || stop "cannot make the run's directory"; say "T=$T"; }
save
for id in $RUN_H; do
  begin "H$id"
  "s_H$id"
  finish
done

if [ "$LIMITED" = 0 ]; then
  PART="the first approval"
  cd "$ROOT" || stop "cannot enter $ROOT"
  say ""
  say "== $PART: the values"
  page_block P "## The values, the builds and the signatures"
  say "R=$R"
  save
  for id in $RUN_P; do
    case "$id" in
      23) say ""; page_block P "## Approvals" ;;
    esac
    begin "P$id"
    "s_P$id"
    finish
  done
fi
STARTED=0
trap '' HUP INT TERM
undo
trap interrupted HUP INT TERM
last_questions
summary
if [ "$DIFFS" = 0 ] && [ -z "$LEFT" ]; then leave 0; fi
leave 1
