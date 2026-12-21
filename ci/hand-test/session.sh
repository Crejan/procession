#!/bin/sh
# The one hand session at a release candidate, on a Mac: what only a Mac can show, and only where the code of that
# property changed since its newest clean record. It finds what it needs, lists each property as owed or covered with
# the minutes a person is needed, asks once whether to go on, and then runs the hand scripts that exist for what is owed:
# first what needs nobody (the builds, the Mac's own tests), then one block with the person (sudo, every signature, the
# package, the setup, the approval, the windows, the removal), then again what needs nobody, and last the full sweep
# (below). One record of it. The operator's, on a Mac, in Terminal of the logged-in session (not over ssh), from the root of
# the checkout on the candidate, whose package ci/package/build-mac.sh and sign-mac.sh have made (doc/mvp-install.md,
# section 2):
#   sh ci/hand-test/session.sh
#   sh ci/hand-test/session.sh --rc 2      the second candidate: preserve on a Mac too
#   sh ci/hand-test/session.sh --list      only the list; changes nothing, on any machine
#   sh ci/hand-test/session.sh --undo      every part's undo
# SESSION_TTY and SESSION_ROOT are for its test (tests/session-test.sh) alone.
# It takes no value: the commit is the checkout's own, the release the tag release-* on it, the package the one sign-mac.sh
# made of that tag, the identity and the team those of the keychain's Developer ID Application identity, the site bundle
# the one in Downloads. The key holder's profile is the one the build scripts' values name
# (~/procession-archives/mac-release.values, holder_profile=), else the one doc/mvp-install.md, section 2, keeps, else the
# one in Downloads; it is asked for only where none of them has it. Where there are several of one, one question asks for
# its number.
# The key holder is a property this session lists and does not run: its first signed run (crates/p-ledge/mac/hand-test/run.sh) has
# a run of its own. Where only files that hand-test/holder-steps.table names changed since the newest whole record, the list says
# which steps are owed and the command (run.sh --steps LIST); a limited record counts on top of the whole one (measure_holder).
# The full sweep (sh ci/sweep/sweep.sh) is a property of the session that needs nobody. It is owed where any file but a
# `.md` changed since its newest clean record. It runs last: nobody is needed any more, the parts have ended (the package among them,
# removed where no keys are left in it), and it builds into target/ over the programs they ran, so none of them is disturbed.
# The session builds nothing beside it; start no other build on the Mac while it runs. It gets nothing on its input, a short temporary directory of its own (the one of a
# person's session is too long for the tests' Unix sockets), the locale this script was started with, and `caffeinate -i`
# where that is there, so that the Mac does not sleep for want of a person. Its record is sweep-<time>.log, with each step's
# result, and the steps' logs lie beside it in steps-of-sweep-<time>/. A red step does not end the session. A step that says
# SKIPPED is named and not counted as shown: the sweep stays owed, except where only linux-check was skipped, a check for
# Linux that the landing check makes there. Beyond what the build needs, the Mac needs for it rustfmt and clippy (without
# them its steps fmt, clippy and clippy-sets are red) and restic on the PATH (without it reserve-engine says SKIPPED); the
# session names what is missing before it asks whether to go on, and installs nothing.
# Exit code: 0 every part this session runs for what is owed went as expected, or nothing is owed, or the undo or the list is
# done (the list and the record name what is owed and no part of this session shows); 1 a part differed or was not run, or
# something is left; 2 it could not start.
# Where a work directory of a hand script is left on the Mac, the last lines of the session name each, with the command
# that removes it: of a session, of a refusal and of --undo (a power loss or kill -9 leaves a script's signed copies in
# its work directory, doc/adr/a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks.md).
#
# With --rc 2, preserve's first backup and restore (crates/p-reserve/mac/hand-test/first-backup-run.sh) runs against the
# person's own pledge, not against directories of a test: before the session, that person has set pledge up from the site's
# bundle with a backup, has been enrolled (person enrol --in-person) and the bound key's line is in the account at the provider (by the site's
# converge, or by hand where none reaches it), and has taken the package away
# again (sudo sh /usr/local/libexec/pledge/uninstall.sh: keys and state stay). Without that its properties are listed as
# not shown. That part writes only to a test repository beside the site's path (the target's backup.path with -hand-test
# added to its last segment, in the same account); the site's path, where the person's own repository lies, is only read, and
# the part stops where the test path holds a backup that is not its own.
# WHAT IT DOES NOT SHOW: the VPN profiles, but for what pledge's app shows of them (pledgeappvpn runs their script with the app,
# crates/p-ledge/doc/vpn-on-a-mac.md); with --rc 1, that the administrator's `person
# enrol --in-person` shows the fingerprint of preserve's key and that preserve's first backup logs in with it, and
# preserve's app with a backup to show (it is looked at with --rc 2, in first-backup-run.sh); what a person sees of
# pledge's app as the package installs it (the looks run a build of the checkout against a pledge of the checkout; of the
# installed app only that the release's pledge lets it in is shown, package-run.sh --phase app); the repository password
# in preserve's app on a Mac where it was made before; and whatever the record lists as not run. The minutes are
# estimates, not measured.
set -u
umask 022
# The sweep keeps the locale this was started with, as the Mac build does.
unset START_LC_ALL
if [ "${LC_ALL+set}" = set ]; then START_LC_ALL=$LC_ALL; fi
LC_ALL=C
export LC_ALL
unset CARGO_TARGET_DIR CDPATH

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
ROOT=$(cd "$HERE/../.." && pwd -P) || exit 2
PLEDGE_HAND=$ROOT/crates/p-ledge/mac/hand-test
RESERVE_HAND=$ROOT/crates/p-reserve/mac/hand-test
TARGET=$ROOT/target
. "$PLEDGE_HAND/found.sh" || exit 2

HOLDER_ID=de.c-it-work.procession.pledge.holder
SNAPSHOT_ID=de.c-it-work.procession.preserve.helper

usage() {
  cat <<'USAGE'
usage, from the root of the checkout on the release candidate:
  sh ci/hand-test/session.sh [--rc 1|2]
      lists what a person at a Mac has to show for this commit, asks whether to go on, and runs it
  sh ci/hand-test/session.sh --list [--rc 1|2]
      only the list; it changes nothing
  sh ci/hand-test/session.sh --undo
      runs the undo of every part that left something, and says what is still there
  --records DIR   for --list and a test: where the records are; ~/procession-archives/hand-checks otherwise
  --any-os        for a test: run on a machine that is no Mac; the record says so
USAGE
}

# The work directories of the hand scripts that have one in the temporary directory, by the names the scripts give them.
tmp=${TMPDIR:-/tmp}
HELPER_WORK=${tmp%/}/preserve-helper-hand-test
SFTP_WORK=${tmp%/}/preserve-sftp-hand-test
BOUND_WORK=${tmp%/}/pledge-bound-hand-test
FIRST_WORK=${tmp%/}/preserve-first-backup-hand-test
# work_dir_left DIR SCRIPT: where DIR is there, a line with it and the command of SCRIPT that removes it.
work_dir_left() {
  [ ! -e "$1" ] || printf 'LEFT: %s ; remove it with: sh "%s" --undo\n' "$1" "$2"
}
work_dirs_left() {
  work_dir_left "$HELPER_WORK" "$RESERVE_HAND/helper-run.sh"
  work_dir_left "$SFTP_WORK" "$RESERVE_HAND/sftp-run.sh"
  work_dir_left "$BOUND_WORK" "$PLEDGE_HAND/bound-run.sh"
  work_dir_left "$FIRST_WORK" "$RESERVE_HAND/first-backup-run.sh"
}

refuse() { echo "STOP: $*" >&2; echo "NOT DONE: nothing was run" >&2; work_dirs_left >&2; exit 2; }

MODE=run RC_NO=1 RECORDS='' ANY_OS=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --rc) [ "$#" -ge 2 ] || refuse "--rc needs 1 or 2"; RC_NO=$2; shift 2 ;;
    --list) MODE=list; shift ;;
    --undo) MODE=undo; shift ;;
    --records) [ "$#" -ge 2 ] || refuse "--records needs a directory"; RECORDS=$2; shift 2 ;;
    --any-os) ANY_OS=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) refuse "an argument this script does not have: $1" ;;
  esac
done
case "$RC_NO" in 1|2) ;; *) refuse "--rc is 1 or 2" ;; esac
[ -n "${HOME:-}" ] || refuse "HOME is not set"
[ -n "$RECORDS" ] || RECORDS=$HOME/procession-archives/hand-checks

# -- the properties ------------------------------------------------------------------------------------------------------------
# Each property only a Mac shows: what it is, the code it is about, and what a record has to show for it. A property is
# covered while its code is as it was at the commit of its newest clean record. The hand scripts and pages are in no list
# of a person's property: a change of theirs asks for no new run of a person. The sweep, which tests the scripts and needs
# nobody, is owed after a change of any file but a `.md`.
PROPERTIES_1="holder package setup backup approval withdrawn look answers reads identity control pty swift pledgeappbuild pledgeapp pledgeappvpn appadmitted preserveappadmitted"
# The properties of preserve's first backup, in the words first-backup-run.sh has for them.
FIRST_BACKUP="appsetup first asks schedule account pruned app appaccess appcounts appsettings notify loginitem refusals relay xpctarget form"
PROPERTIES_2="helper sftp service agentsock $FIRST_BACKUP"

title_of() {
  case $1 in
    holder) echo "the key holder itself" ;;
    package) echo "install and removal of the signed package" ;;
    setup) echo "a person's setup against the installed package" ;;
    backup) echo "preserve's bound key, made at setup and named to the site" ;;
    approval) echo "the window and the system's prompt in a request (steps 24, 28, 29)" ;;
    withdrawn) echo "nothing_is_approved_after_a_withdrawal_a_block_or_the_delegations_end, on the screen (step 30a; the refusal itself the guest shows, the sweep's step probe-broker on Linux)" ;;
    look) echo "the window as a person sees it (window steps 3, 6)" ;;
    answers) echo "the window's own endings (window steps 4, 5, 7)" ;;
    reads) echo "what pledge makes of each button (window steps 8 to 12)" ;;
    identity) echo "who a program is, as macOS says it" ;;
    control) echo "who is let in on control.sock, and what each may say" ;;
    pty) echo "the terminal tests of p-ledge and p-ermit" ;;
    swift) echo "the Swift tests of the holder and the window" ;;
    pledgeappbuild) echo "pledge's app compiles on a Mac, and the front ends' checks pass there" ;;
    pledgeapp) echo "pledge's app as a person sees and uses it" ;;
    pledgeappvpn) echo "pledge's app shows the VPN and takes its certificate (with M1 of vpn-profiles-on-a-mac)" ;;
    appadmitted) echo "a release's pledge lets the installed app in, and not its program signed ad hoc" ;;
    preserveappadmitted) echo "a release's pledge answers the installed preserve.app, and not its program signed ad hoc, and its window is drawn on a Mac with no site" ;;
    helper) echo "preserve's snapshot helper (grants of Full Disk Access)" ;;
    sftp) echo "preserve over Apple's ssh, and preserve serve" ;;
    service) echo "whom pledge's bound key service serves" ;;
    agentsock) echo "preserve's bound key, kept from agent.sock" ;;
    first) echo "preserve's first backup and restore, with the enrolled key" ;;
    asks) echo "the question before preserve shows what a backup holds" ;;
    schedule) echo "preserve's schedule: power, network, a quiet moment" ;;
    account) echo "preserve's account at the provider" ;;
    pruned) echo "a pruned backup in the provider's own snapshots" ;;
    refusals) echo "the configurations and host keys preserve refuses" ;;
    relay) echo "preserve's own ssh alone gets preserve's login" ;;
    xpctarget) echo "preserve takes its target from pledge alone" ;;
    form) echo "a release never takes the development form" ;;
    appsetup) echo "preserve's app at setup: no line of the key, and the password once" ;;
    app) echo "preserve's app as a person sees and uses it, and only declines macOS's question" ;;
    appaccess) echo "preserve's app shows a missing Full Disk Access, and no more once granted" ;;
    appcounts) echo "preserve's app shows the last snapshot's files and size, and a backup of nothing" ;;
    appsettings) echo "preserve's app changes what is backed up and when: folders, what is left out, the schedule and the retention" ;;
    notify) echo "the apps ask once for notifications and say nothing private" ;;
    loginitem) echo "the apps start at login, and the person can stop it" ;;
    sweep) echo "the full sweep on this Mac, with nobody" ;;
  esac
}

# paths_of PROPERTY: git pathspecs of its code.
paths_of() {
  l=crates/p-ledge s=crates/p-ledge/src r=crates/p-reserve/src c=crates/p-reserve-core/src
  x="crates/p-ermit/src/xpc.rs crates/p-ermit/src/xpc"
  window="$l/mac/dialog $l/mac/src/Wire.swift $l/mac/tools/dialog-drive :(exclude)$l/mac/dialog/scripted"
  asking="$s/dialog.rs $s/dialog_process.rs $s/holder.rs $s/holder_xpc.rs $s/holder_service.rs $s/holders.rs crates/p-ermit/src/xpc.rs"
  # The app's own files. That its front ends and pledge understand each other, the sweep's step mac-apps shows.
  app="mac/apps/Package.swift mac/apps/Sources/SocketClient mac/apps/Sources/PledgeModel mac/apps/Sources/AppFrame mac/apps/Sources/PledgeApp mac/apps/bundle.sh mac/apps/icon.sh mac/apps/icons/pledge.svg mac/apps/icons/render.swift mac/apps/bundle/pledge.plist"
  # preserve's app's own files, likewise.
  papp="mac/apps/Package.swift mac/apps/Sources/SocketClient mac/apps/Sources/PreserveModel mac/apps/Sources/AppFrame mac/apps/Sources/PreserveApp mac/apps/bundle.sh mac/apps/icon.sh mac/apps/icons/preserve.svg mac/apps/icons/render.swift mac/apps/bundle/preserve.plist"
  case $1 in
    sweep) echo ". :(exclude)*.md" ;;
    pledgeappbuild) echo "$app mac/apps/Sources/FrontChecks" ;;
    pledgeapp) echo "$app" ;;
    # The app's files and what pledge says of the VPN: the commands, the state, the event, the profile.
    pledgeappvpn) echo "$app $s/vpn_state.rs $s/vpn_renew.rs $s/vpn_retire.rs $s/vpn_profile.rs $s/vpn_key.rs $s/status.rs $s/events.rs" ;;
    # Who is let in. The app's signature itself is looked at by the package's checks (steps 39 and 40).
    appadmitted) echo "$s/control_rules.rs $s/code_identity.rs $s/code_signature_mac.rs $s/peer.rs crates/p-ermit/src/peer.rs $s/package_form.rs mac/apps/bundle/pledge.plist" ;;
    preserveappadmitted) echo "$s/control_rules.rs $s/code_identity.rs $s/code_signature_mac.rs $s/peer.rs crates/p-ermit/src/peer.rs $s/package_form.rs $papp" ;;
    # The setup asks pledge by way of its model of control.sock too.
    appsetup) echo "$papp mac/apps/Sources/PledgeModel $r/site.rs $s/target_service.rs" ;;
    app) echo "$papp $r/serve $r/owner.rs crates/p-reserve/mac/owner.m" ;;
    appaccess) echo "$papp $r/serve $c/snapshot/fda.rs" ;;
    # The app's files, and what says the counts: the engine's summary, the ledger and its file, health and the daemon's answers.
    appcounts) echo "$papp $r/serve $r/health.rs $r/site.rs $c/ledger.rs $c/textfile.rs $c/health.rs $c/engine.rs $c/rustic.rs $c/leave_out.rs" ;;
    # The app's files, the daemon's requests and the files they keep: choices.json, the excludes' file and what a backup leaves out, and
    # what the schedule and the prune go by.
    appsettings) echo "$papp $r/serve $r/choices.rs $r/config.rs $r/site.rs $c/leave_out.rs $c/schedule.rs $c/engine.rs" ;;
    # Both apps: what the rule says (the models and the frame that posts) and what the daemons give it: the health of a pair
    # for preserve's, the VPN's state and its profile record for pledge's.
    notify) echo "$papp mac/apps/Sources/PledgeModel mac/apps/Sources/PledgeApp $r/serve $r/health.rs $c/health.rs $s/vpn_state.rs $s/vpn_renew.rs $s/status.rs" ;;
    loginitem) echo "$papp mac/apps/Sources/PledgeApp mac/apps/bundle/pledge.plist" ;;
    holder) echo "$l/mac/src $l/mac/service/Info.plist.in $l/mac/service/entitlements.in $l/mac/service/agent.plist.in" ;;
    package) echo "ci/package/package.sh ci/package/build-mac.sh ci/package/sign-mac.sh ci/package/mac-values.sh $l/mac/package $l/mac/service $s/package_form.rs crates/p-reserve/mac/package" ;;
    setup) echo "$s/setup*.rs $s/site_bundle.rs $s/enrolment.rs $s/own_keys.rs $s/vpn_key.rs $asking $l/mac/src $l/mac/dialog :(exclude)$s/setup_tests* :(exclude)$l/mac/dialog/scripted" ;;
    backup) echo "$s/backup.rs $s/bound_service.rs $s/enrolment.rs $s/setup.rs $s/own_keys.rs" ;;
    approval) echo "$s/approvals.rs $asking $l/mac/src $l/mac/dialog :(exclude)$l/mac/dialog/scripted" ;;
    # A waiting request's window and prompt go. A block closes them the same way: pledge's side of it the sweep shows.
    withdrawn) echo "$s/approvals.rs $s/agents.rs $asking $l/mac/src $l/mac/dialog :(exclude)$l/mac/dialog/scripted" ;;
    look|answers) echo "$window" ;;
    reads) echo "$window $s/dialog.rs $s/dialog_process.rs $l/examples/dialog-ask.rs" ;;
    identity) echo "$s/code_identity.rs $s/code_signature_mac.rs $s/peer.rs crates/p-ermit/src/peer.rs $l/examples/program-identity.rs" ;;
    control) echo "$s/control_rules.rs $s/code_identity.rs $s/code_signature_mac.rs $s/peer.rs crates/p-ermit/src/peer.rs $l/examples/control-peer.rs" ;;
    pty) echo "$l/src $l/tests $l/Cargo.toml crates/p-ermit/src crates/p-ermit/Cargo.toml" ;;
    swift) echo "$l/mac/src $l/mac/dialog $l/mac/tests $l/mac/tools $l/mac/service $l/mac/Makefile" ;;
    helper) echo "crates/p-reserve/src/helper.rs crates/p-reserve/src/owner.rs crates/p-reserve/mac/owner.m crates/p-reserve/mac/package crates/p-reserve-core/src/snapshot crates/p-ermit/src/xpc.rs" ;;
    sftp) echo "crates/p-reserve/src crates/p-reserve/tests crates/p-reserve/mac/owner.m crates/p-reserve-core/src crates/p-reserve-core/tests" ;;
    service) echo "$s/bound_service.rs $s/holder_xpc.rs $s/code_signature_mac.rs $s/code_identity.rs $s/control_rules.rs $s/serve.rs crates/p-ermit/src/xpc.rs crates/p-ermit/src/xpc $l/mac/service/serve.plist.in" ;;
    agentsock) echo "$s/agent_conn.rs $s/policy.rs $s/serve.rs $s/backup.rs" ;;
    first) echo "$r/write.rs $r/repo.rs $r/site.rs $r/helper.rs $c/rustic.rs $c/sftp.rs $c/relay.rs $c/snapshot $s/backup.rs $s/bound_service.rs $s/target_service.rs" ;;
    asks) echo "$r/owner.rs crates/p-reserve/mac/owner.m $r/serve $r/repo.rs $r/maintain.rs" ;;
    schedule) echo "$c/schedule.rs $c/platform.rs $r/serve" ;;
    account) echo "$c/sftp.rs" ;;
    pruned) echo "$c/sftp.rs $c/rustic.rs $r/maintain.rs" ;;
    refusals) echo "$r/config.rs $r/site.rs $c/sftp.rs $s/backup.rs" ;;
    relay) echo "$c/relay.rs $c/sftp.rs $s/bound_service.rs $s/agent_conn.rs $x" ;;
    xpctarget) echo "$s/target_service.rs $r/site.rs $x" ;;
    form) echo "$r/site.rs crates/p-reserve/build.rs $s/serve.rs $s/package_form.rs ci/package/package.sh $x" ;;
  esac
}

# needs_of PROPERTY: what has to have a clean record, one a line: the records' prefixes, the kind of look, its argument.
needs_of() {
  case $1 in
    package) printf 'package part %s\n' install checks remove ;;
    setup) echo "setup every -" ;;
    backup) echo "setup backup -" ;;
    approval) printf 'installed-approval,first-approval step %s\n' P24 P28 P29 ;;
    withdrawn) echo "installed-approval,first-approval step P30a" ;;
    look) printf 'window step %s\n' 3 6 ;;
    answers) printf 'window step %s\n' 4 5 7 ;;
    reads) printf 'window step %s\n' 8 9 10 11 12 ;;
    identity) echo "identity phase -" ;;
    control) echo "control phase -" ;;
    pty) echo "pty every -" ;;
    swift) echo "mac-tests every -" ;;
    pledgeappbuild) echo "pledge-app part build" ;;
    pledgeapp) echo "pledge-app part look" ;;
    pledgeappvpn) echo "vpn part app" ;;
    appadmitted) printf 'package step %s\n' 41 42 43 ;;
    preserveappadmitted) printf 'package step %s\n' 46 47 48 ;;
    helper) echo "helper checks -" ;;
    sftp) echo "sftp checks -" ;;
    service) echo "bound checks -" ;;
    agentsock) echo "setup agentsock -" ;;
    first|asks|schedule|account|pruned|refusals|relay|xpctarget|form|appsetup|app|appaccess|appcounts|appsettings|notify|loginitem) echo "first-backup step $1" ;;
    sweep) echo "sweep every -" ;;
  esac
}

# -- the records ---------------------------------------------------------------------------------------------------------------
every_step() { grep -Eq '^every step as expected,? or to see$' "$1"; }

# commit_of RECORD: the commit it was made on, in the words of whichever script wrote it.
commit_of() {
  awk '/^commit of this checkout: |^commit of the run \(HEAD\): |^this record is for the commit / { print $NF; exit }
       /^HEAD: / { print $2; exit }
       /^\+ git -C .* rev-parse HEAD$/ { if ((getline) > 0) print $1; exit }' "$1"
}

# broke_off RECORD: the record of a run that stopped, did not do all it planned, or has a step that differs or stopped. Only
# run.sh writes the result block of such a run (abandon, with its differences line); the others write their line of a clean
# run (every step as expected, all checks as expected) after the last step only.
broke_off() {
  grep -Eq '^STOPPED: |^NOT DONE' "$1" || grep -Eq '^( *\| )?[A-Za-z0-9]+: (differs|STOP)' "$1"
}

# clean RECORD KIND ARG: whether the record shows that need as expected.
clean() {
  case $2 in
    every) every_step "$1" ;;
    part) grep -Eqx "part: ($3|all)" "$1" && every_step "$1" ;;
    # The line of the check that the enrolment request names the bound key: a record without it does not show that.
    backup) every_step "$1" && grep -Eq '^bundle: .* backup 1$' "$1" && grep -q 'mac_backup_key_is_the_enrolled_bound_key: ' "$1" ;;
    step) grep -Eq "^( *\| )?$3: as expected\$" "$1" && ! grep -Eq "^( *\| )?$3: (differs|STOP)" "$1" ;;
    phase) grep -q '^== step 4: ' "$1" && every_step "$1" ;;
    checks) grep -q '^all checks as expected, for commit ' "$1" ;;
    agentsock) every_step "$1" && grep -q '^bound_key_not_on_agent_sock: ' "$1" ;;
    # A whole first signed run without a difference; or the run of 2026-12-06 at b7d8467, whose differences were judged
    # and are none of the key holder's.
    holder)
      grep -q '^== the first signed run' "$1" || return 1
      # A limited run names its steps and never stands as a whole one.
      ! grep -q '^steps: ' "$1" || return 1
      # A run that stopped writes its result block too, with differences: 0 where no step differed before it stopped.
      grep -qx 'differences: 0' "$1" && ! broke_off "$1" && return 0
      case "$(commit_of "$1")" in b7d8467*) return 0 ;; esac
      return 1 ;;
  esac
}

# newest_clean PREFIXES KIND ARG: the path of the newest record of those that is clean for it; nothing where none is.
newest_clean() {
  for prefix in $(printf '%s' "$1" | tr ',' ' '); do
    for f in "$RECORDS/$prefix"-[0-9a-f]*; do
      [ -f "$f" ] || continue
      stamp=$(printf '%s' "${f##*/}" | sed -n 's/.*\([0-9]\{8\}T[0-9]\{6\}Z\).*/\1/p')
      [ -z "$stamp" ] || printf '%s %s\n' "$stamp" "$f"
    done
  done | sort -r | while IFS=' ' read -r stamp f; do
    if clean "$f" "$2" "$3"; then printf '%s\n' "$f"; break; fi
  done
}

# -- the key holder: a whole run, or a limited one on top of it -------------------------------------------------------------------
# hand-test/holder-steps.table says which steps of the first signed run show each file of the holder's paths. A limited run
# (run.sh --steps) counts only on top of the newest clean whole record W, at B: its commit C descends from B, the holder's paths
# do not change from C to HEAD, its steps include those of every file that changed from B to C, and no such file is missing
# from the table. Changes add up against W, never against a limited record. A step of its setup, its named steps or its undo
# that differs or stops makes it unclean.
HOLDER_TABLE=$PLEDGE_HAND/holder-steps.table
# holder_steps FILE: the steps the table names for the file (a line for it, else for its directory), with commas; a dash where
# no step shows it (it is built into no program a person runs); nothing where the table names none.
holder_steps() {
  awk -v f="$1" '$1 == f { print $2; exit } END { }' "$HOLDER_TABLE" 2> /dev/null | grep . && return
  awk -v f="$1" 'substr($1, length($1)) == "/" && index(f, $1) == 1 { print $2; exit }' "$HOLDER_TABLE" 2> /dev/null
}
# holder_union FILES...: the steps of all those files, one a line, in order (none where only files without a step changed);
# fails where one of them is in no line of the table.
holder_union() {
  all=''
  for f in "$@"; do
    steps=$(holder_steps "$f")
    [ -n "$steps" ] || return 1
    [ "$steps" = - ] || all="$all$steps,"
  done
  printf '%s\n' "$all" | tr ',' '\n' | grep . | sort -un
  return 0
}
# limited_clean RECORD: a limited record whose every step is as expected, to the end of the run.
limited_clean() {
  list=$(sed -n 's/^steps: //p' "$1")
  [ -n "$list" ] && [ "$(grep -c '^steps: ' "$1")" = 1 ] || return 1
  grep -q '^== the first signed run' "$1" && return 1
  grep -qx 'differences: 0' "$1" || return 1
  ! broke_off "$1" || return 1
  for n in $(printf '%s' "$list" | tr ',' ' '); do
    grep -Eq "^( *\| )?H$n: as expected\$" "$1" || return 1
  done
}
# holder_minutes N: what a limited run of N named steps asks of a person, an estimate: about six minutes for the signatures'
# prompts and the retiring of the keys, one for each named step.
holder_minutes() { echo $((6 + $1)); }

# measure_holder: as measure, for the holder. HOLDER_NEED is the steps a limited run has to name, with commas, where one can
# show what changed since the whole record, and nothing where only a whole run can.
measure_holder() {
  STATE=covered WHY='' HOLDER_NEED=''
  whole=$(newest_clean first-approval holder -)
  if [ -z "$whole" ]; then STATE=owed WHY="no clean whole record"; return; fi
  b=$(commit_of "$whole")
  if ! git -C "$ROOT" rev-parse --verify -q "$b^{commit}" > /dev/null 2>&1; then
    STATE=owed WHY="${whole##*/} names a commit this checkout does not have"
    return
  fi
  b=$(git -C "$ROOT" rev-parse --short=7 "$b^{commit}")
  paths=$(paths_of holder)
  if (set -f; git -C "$ROOT" diff --quiet "$b" HEAD -- $paths) 2> /dev/null; then
    WHY="${whole##*/} ($b)"
    return
  fi
  STATE=owed WHY="its code changed since the whole record ${whole##*/} ($b)"
  # What changed since it, and whether the table can say which steps show it.
  (set -f; git -C "$ROOT" diff --name-only "$b" HEAD -- $paths) > "$WORK/holder-files" 2> /dev/null
  if ! need=$(holder_union $(cat "$WORK/holder-files")); then
    WHY="$WHY; a changed file is in no line of the table, so only the whole run shows it"
    return
  fi
  if [ -z "$need" ]; then
    STATE=covered WHY="${whole##*/} ($b); what changed since is built into no program a person runs ($(tr '\n' ' ' < "$WORK/holder-files" | sed 's/ $//'))"
    return
  fi
  HOLDER_NEED=$(printf '%s' "$need" | tr '\n' ',' | sed 's/,$//')
  WHY="$WHY; its changed files are shown by steps $HOLDER_NEED"
  for f in $(ls "$RECORDS"/holder-steps-[0-9]*.log 2> /dev/null | sort -r); do
    limited_clean "$f" || continue
    c=$(commit_of "$f")
    git -C "$ROOT" rev-parse --verify -q "$c^{commit}" > /dev/null 2>&1 || continue
    git -C "$ROOT" merge-base --is-ancestor "$b" "$c" 2> /dev/null || continue
    (set -f; git -C "$ROOT" diff --quiet "$c" HEAD -- $paths) 2> /dev/null || continue
    # Its steps include the steps of every file that changed from the whole record to its own commit.
    (set -f; git -C "$ROOT" diff --name-only "$b" "$c" -- $paths) > "$WORK/holder-files-c" 2> /dev/null
    need_c=$(holder_union $(cat "$WORK/holder-files-c")) || continue
    have=$(sed -n 's/^steps: //p' "$f" | tr ',' '\n')
    missing=''
    for n in $need_c; do printf '%s\n' "$have" | grep -qx "$n" || missing=1; done
    [ -z "$missing" ] || continue
    STATE=covered WHY="${whole##*/} ($b) and ${f##*/} (steps $(sed -n 's/^steps: //p' "$f"))"
    HOLDER_NEED=''
    return
  done
}

# measure PROPERTY: STATE is covered or owed, WHY the records that cover it or what is missing.
measure() {
  if [ "$1" = holder ]; then measure_holder; return; fi
  STATE=covered WHY=''
  needs_of "$1" > "$WORK/needs"
  while IFS=' ' read -r prefixes kind arg <&4; do
    f=$(newest_clean "$prefixes" "$kind" "$arg")
    if [ -z "$f" ]; then
      STATE=owed WHY="no clean record"
      [ "$arg" = - ] || WHY="no clean record of $arg"
      break
    fi
    c=$(commit_of "$f")
    if ! git -C "$ROOT" rev-parse --verify -q "$c^{commit}" > /dev/null 2>&1; then
      STATE=owed WHY="${f##*/} names a commit this checkout does not have"
      break
    fi
    c=$(git -C "$ROOT" rev-parse --short=7 "$c^{commit}")
    # The pathspecs are for git, not for the shell.
    if ! (set -f; git -C "$ROOT" diff --quiet "$c" HEAD -- $(paths_of "$1")) 2> /dev/null; then
      STATE=owed WHY="its code changed since ${f##*/} ($c)"
      break
    fi
    case "$WHY" in *"${f##*/}"*) ;; *) WHY="${WHY:+$WHY, }${f##*/} ($c)" ;; esac
  done 4< "$WORK/needs"
}

owed() { case " $OWED " in *" $1 "*) return 0 ;; esac; return 1; }

# measure_all: OWED, the properties to show; the list in $WORK/list.
measure_all() {
  OWED=''
  properties=$PROPERTIES_1
  [ "$RC_NO" = 1 ] || properties="$properties $PROPERTIES_2"
  # Last, as it runs.
  properties="$properties sweep"
  : > "$WORK/list"
  for p in $properties; do
    measure "$p"
    [ "$STATE" = covered ] || OWED="$OWED $p"
    printf '  %-7s  %s: %s\n' "$STATE" "$(title_of "$p")" "$WHY" >> "$WORK/list"
  done
}

# plan: what the session runs for what is owed, and the minutes a person is needed (estimates).
plan() {
  SETUP=0 APPROVAL=0 APPROVAL_STEPS='' HELPER=0 BOUND=0 NEED_PKG=0 SIGNS=0 WINDOW_STEPS='' MINUTES=0 PARTS='' FIRST_OWED=''
  for p in $FIRST_BACKUP; do ! owed "$p" || FIRST_OWED="${FIRST_OWED:+$FIRST_OWED,}$p"; done
  if owed setup || owed backup || owed agentsock; then SETUP=1; fi
  if owed service; then BOUND=1; fi
  # The steps of the first approval that run against the installed package: those of what is owed.
  ! owed approval || APPROVAL_STEPS=24,28,29
  ! owed withdrawn || APPROVAL_STEPS=${APPROVAL_STEPS:+$APPROVAL_STEPS,}30a
  [ -z "$APPROVAL_STEPS" ] || APPROVAL=1
  if owed helper; then HELPER=1; fi
  if owed look; then WINDOW_STEPS="3,6"; fi
  if owed answers; then WINDOW_STEPS="$WINDOW_STEPS,4,5,7"; fi
  if owed reads; then WINDOW_STEPS="$WINDOW_STEPS,8,9,10,11,12"; fi
  WINDOW_STEPS=${WINDOW_STEPS#,}
  if owed package || owed appadmitted || owed preserveappadmitted || owed pledgeappvpn || [ "$SETUP$APPROVAL$HELPER$BOUND" != 0000 ] || [ -n "$FIRST_OWED" ]; then NEED_PKG=1; fi
  if owed identity || owed control || owed service; then SIGNS=1; fi
  add() { MINUTES=$((MINUTES + $2)); PARTS="${PARTS:+$PARTS, }$1 $2"; }
  [ "$NEED_PKG" = 0 ] || add "sudo for the package" 1
  [ "$SIGNS" = 0 ] || add "signing (if the keychain asks)" 1
  [ "$SETUP" = 0 ] || add "the setup" 6
  ! owed approval || add "the approval" 5
  # Alone it needs the run's keys and delegation too, which the approval makes anyway.
  if owed withdrawn; then
    if owed approval; then add "a withdrawal while a request waits" 1; else add "a withdrawal while a request waits, with its keys" 3; fi
  fi
  ! owed look || add "two looks at the window" 2
  ! owed answers || add "the window's endings" 1
  ! owed reads || add "the window's buttons" 3
  ! owed pledgeapp || add "pledge's app" 6
  ! owed pledgeappvpn || add "pledge's app and the VPN, with the administrator" 15
  ! owed appadmitted || add "the installed app against the release's pledge" 2
  ! owed preserveappadmitted || add "the installed preserve.app against the release's pledge, and its window" 3
  [ "$HELPER" = 0 ] || add "the snapshot helper and Full Disk Access" 10
  [ -z "$FIRST_OWED" ] || add "preserve's first backup: its start" 2
  ! owed first || add "the first backup and restore" 3
  ! owed asks || add "preserve's questions" 6
  ! owed schedule || add "preserve's schedule" 8
  ! owed account || add "the provider's account" 2
  ! owed pruned || add "a pruned backup (5 more at the site's host where the account does not see the provider's snapshots)" 1
  ! owed appsetup || add "preserve's app at setup" 4
  ! owed app || add "preserve's app" 8
  ! owed appaccess || add "preserve's app without Full Disk Access" 3
  ! owed appcounts || add "preserve's app and the counts of the last snapshot" 5
  ! owed appsettings || add "preserve's app: folders, what is left out, the schedule and the retention" 15
  ! owed notify || add "the apps' notifications" 10
  ! owed loginitem || add "the apps' login items" 5
}

# sweep_time: how long the sweep runs, by the newest of its records that holds it.
sweep_time() {
  newest=$(for f in "$RECORDS"/sweep-[0-9]*.log; do
    if [ -f "$f" ] && grep -q '^took: [0-9]* seconds$' "$f"; then printf '%s\n' "$f"; fi
  done | sort | tail -n 1)
  if [ -z "$newest" ]; then echo "not known: no record holds one"; return; fi
  seconds=$(sed -n 's/^took: \([0-9]*\) seconds$/\1/p' "$newest" | tail -n 1)
  echo "about $(((seconds + 59) / 60)) minutes, as in ${newest##*/}"
}

print_list() {
  echo "What only a Mac shows of the commit $COMMIT, candidate $RC_NO:"
  cat "$WORK/list"
  if [ "$MINUTES" = 0 ]; then echo "A person is needed for nothing."
  else echo "A person is needed for about $MINUTES minutes (estimates, not measured): $PARTS."
  fi
  if owed sweep; then
    echo "The full sweep needs 0 minutes of a person and runs last. Its unattended time is $(sweep_time)."
  fi
  if owed holder; then
    if [ -n "$HOLDER_NEED" ]; then
      echo "NOT run by this session: the key holder, owed above for steps $HOLDER_NEED of its run alone, has a run of its own, about $(holder_minutes "$(printf '%s\n' "$HOLDER_NEED" | tr ',' '\n' | wc -l | tr -d ' ')") minutes of a person (estimate: six for its signatures and keys, one for each step), from crates/p-ledge/mac: sh hand-test/run.sh --steps $HOLDER_NEED"
    else
      echo "NOT run by this session: the key holder, owed above, has a run of its own, about 70 minutes of a person (its two whole runs took 67 and 75), from crates/p-ledge/mac: sh hand-test/run.sh"
    fi
  fi
  echo "Not part of this session: the VPN profiles but for pledge's app's part of them (the site's first dial)."
  [ "$RC_NO" != 2 ] || echo "Not part of this session, its own script after it: the switch of an adopted repository (adopted_repository_opens_only_for_preserve, crates/p-reserve/mac/hand-test/switch-run.sh), about 15 minutes of a person (estimate), once per repository, and the package installed for keeps first."
  [ "$RC_NO" = 2 ] || echo "Not listed: preserve on a Mac, which is the second candidate's (--rc 2)."
}

# -- what is left --------------------------------------------------------------------------------------------------------------
# left: each thing a part has left, one a line. The VPN run is no part of this session.
left() {
  for name in package setup installed-approval first-approval window identity control pty pledge-app; do
    [ ! -e "$RECORDS/$name.state" ] || printf '%s\n' "$RECORDS/$name.state"
  done
  [ ! -e "$HELPER_WORK" ] || printf '%s\n' "$HELPER_WORK"
  [ ! -e "$SFTP_WORK" ] || printf '%s\n' "$SFTP_WORK"
  [ ! -e "$BOUND_WORK" ] || printf '%s\n' "$BOUND_WORK"
  [ ! -e "$RECORDS/first-backup.state" ] || printf '%s\n' "$RECORDS/first-backup.state"
  [ ! -e "$FIRST_WORK" ] || printf '%s\n' "$FIRST_WORK"
}
# keys_left: a run's keys are in the package's key holder: only the installed package can retire them.
keys_left() {
  [ -e "$RECORDS/setup.state" ] || [ -e "$RECORDS/installed-approval.state" ]
}

# installed: the package that this session installed is there, by what package-run.sh wrote down.
installed() { grep -qx "INSTALLED='1'" "$RECORDS/package.state" 2> /dev/null; }

# undo_unattended: the undos that ask nothing of a person.
undo_unattended() {
  [ ! -e "$RECORDS/window.state" ] || sh "$PLEDGE_HAND/window-run.sh" --undo
  [ ! -e "$RECORDS/identity.state" ] || sh "$PLEDGE_HAND/identity-run.sh" --undo
  [ ! -e "$RECORDS/control.state" ] || sh "$PLEDGE_HAND/control-run.sh" --undo
  [ ! -e "$RECORDS/pty.state" ] || sh "$HERE/pty-check.sh" --undo
  [ ! -e "$RECORDS/pledge-app.state" ] || sh "$PLEDGE_HAND/app-run.sh" --undo
  [ ! -e "$HELPER_WORK" ] || sh "$RESERVE_HAND/helper-run.sh" --undo
  [ ! -e "$SFTP_WORK" ] || sh "$RESERVE_HAND/sftp-run.sh" --undo
  [ ! -e "$BOUND_WORK" ] || sh "$PLEDGE_HAND/bound-run.sh" --undo
  if [ -e "$RECORDS/first-backup.state" ] || [ -e "$FIRST_WORK" ]; then sh "$RESERVE_HAND/first-backup-run.sh" --undo; fi
}

# undo_all: the undo of every part that left something; retiring keys and removing the package need the person. The
# package goes last, and not while keys of a part are left.
undo_all() {
  if [ -e "$RECORDS/installed-approval.state" ] || [ -e "$RECORDS/first-approval.state" ]; then sh "$PLEDGE_HAND/run.sh" --undo; fi
  [ ! -e "$RECORDS/setup.state" ] || sh "$PLEDGE_HAND/setup-run.sh" --undo
  undo_unattended
  if [ -e "$RECORDS/package.state" ]; then
    if keys_left; then echo "the package stays installed: keys of a part are left, and only it can retire them"
    else sh "$PLEDGE_HAND/package-run.sh" --undo
    fi
  fi
}

# -- the start -----------------------------------------------------------------------------------------------------------------
if [ "$MODE" != list ]; then
  if [ "$ANY_OS" = 0 ]; then [ "$(uname -s)" = Darwin ] || refuse "this is no Mac"; fi
  [ "$(id -u)" != 0 ] || refuse "run this in your own account, not as root"
  mkdir -p "$RECORDS" || refuse "cannot make $RECORDS"
fi

if [ "$MODE" = undo ]; then
  if [ -z "$(left)" ]; then echo "nothing is left of any part"; exit 0; fi
  undo_all
  if [ -z "$(left)" ]; then echo "nothing is left of any part"; exit 0; fi
  echo "STILL THERE:"
  left
  work_dirs_left
  exit 1
fi

command -v git > /dev/null 2>&1 || refuse "git is not installed"
HEAD_COMMIT=$(git -C "$ROOT" rev-parse --verify HEAD 2> /dev/null) || refuse "$ROOT is no git checkout with a commit"
COMMIT=$(git -C "$ROOT" rev-parse --short=12 HEAD)
WORK=$(mktemp -d "${TMPDIR:-/tmp}/hand-session.XXXXXX") || refuse "cannot make a temporary directory"
trap 'rm -rf "${WORK:?}"' EXIT
trap 'exit 2' HUP INT TERM

measure_all

if [ "$MODE" = list ]; then
  plan
  print_list
  exit 0
fi

# -- preflight: nothing is changed before all of it holds ------------------------------------------------------------------------
TTY=${SESSION_TTY:-/dev/tty}
( : < "$TTY" ) 2> /dev/null || refuse "there is no terminal to answer at: run it in Terminal"
# One opening of the terminal for what the driver itself asks.
exec 3< "$TTY" || refuse "cannot read $TTY"
[ -z "${SSH_CONNECTION:-}${SSH_TTY:-}" ] || refuse "this is a session over ssh: run it in Terminal on the Mac itself"
git -C "$ROOT" status --porcelain > "$WORK/status" 2>&1 || refuse "git status failed"
if [ -s "$WORK/status" ]; then
  cat "$WORK/status" >&2
  refuse "the checkout is not clean (above): the session is for a commit"
fi
if [ -n "$(left)" ]; then
  left >&2
  refuse "an earlier run left what is listed above: sh ci/hand-test/session.sh --undo"
fi

TAG='' PKG='' IDENTITY='' TEAM='' PROFILE='' BUNDLE='' NO_BACKUP=0 NO_TARGET=0 PASSWORD_BEFORE=0 FIRST_RECORD='' VPN_LEFT=0
# preserve's first backup runs against the person's own pledge: where that keeps no backup target, none of it can be shown.
if [ ! -f "$HOME/Library/Application Support/pledge/backup/site.json" ]; then
  kept=''
  for p in $OWED; do
    case " $FIRST_BACKUP " in *" $p "*) NO_TARGET=1 ;; *) kept="$kept $p" ;; esac
  done
  OWED=$kept
fi
# preserve shows its repository password once in a Mac's life: where it was made, the app's setup cannot show that.
if owed appsetup && [ -e "$HOME/Library/Application Support/p-reserve/repository-password" ]; then
  PASSWORD_BEFORE=1
  kept=''
  for p in $OWED; do [ "$p" = appsetup ] || kept="$kept $p"; done
  OWED=$kept
fi
# The bundle first: whether preserve's key can be shown is the bundle's to say, and so what is owed.
if owed setup || owed backup || owed agentsock; then
  command -v perl > /dev/null 2>&1 || refuse "perl is not installed"
  echo "macOS may ask now whether Terminal may access the Downloads folder." >&2
  for file in "$HOME"/Downloads/*.pledge; do
    [ -f "$file" ] && perl "$PLEDGE_HAND/bundle-facts.pl" "$file" > /dev/null 2>&1 && printf '%s\n' "$file"
  done > "$WORK/bundles"
  [ -s "$WORK/bundles" ] || refuse "no site bundle (a file *.pledge) is in Downloads: the file the administrator sent"
  pick "$WORK/bundles" "site bundles in Downloads" || refuse "no bundle was chosen"
  BUNDLE=$PICKED
  perl "$PLEDGE_HAND/bundle-facts.pl" "$BUNDLE" > "$WORK/facts" || refuse "$BUNDLE cannot be read as a site bundle"
  if { owed backup || owed agentsock; } && ! grep -q '^backup_login ' "$WORK/facts"; then
    NO_BACKUP=1
    OWED=$(printf '%s' "$OWED" | sed -e 's/ backup//' -e 's/ agentsock//')
  fi
fi
# The VPN part needs the site's administrator during the run, so it is asked first, not after a setup with a touch. Where the
# administrator cannot enrol the person today, the part is not run and stays owed; nothing else changes.
if owed pledgeappvpn; then
  echo "The part \"pledge's app and the VPN\" needs the site's administrator at hand for about 15 minutes: the run sends your enrolment file,"
  echo "and the administrator enrols you and gives you back the file of the site's signer. Where a second bundle for the same person and"
  echo "the same site is in Downloads, the run asks for a second such file later."
  printf "Can the administrator do that during this session? Type y and return; anything else leaves this part for another day: "
  answer=''
  read -r answer <&3 || answer=''
  if [ "$answer" != y ]; then
    VPN_LEFT=1
    OWED=$(printf '%s' "$OWED" | sed -e 's/ pledgeappvpn//')
  fi
fi
plan
if [ -n "$OWED" ]; then
  for tool in cargo make swiftc perl codesign security pgrep sudo; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"
  done
fi
if owed pledgeappbuild || owed pledgeapp; then
  for tool in swift pbcopy pbpaste; do
    command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed (mac/apps/README.md says what the Mac needs)"
  done
fi
if owed pledgeappbuild || owed pledgeapp || owed pledgeappvpn || owed appadmitted || owed loginitem; then
  ! pgrep -f 'pledge.app/Contents/MacOS/pledge-app' > /dev/null 2>&1 || refuse "pledge's app is running: quit it first (the key symbol in the menu bar, Quit)"
fi
if owed appsetup || owed app || owed appaccess || owed appcounts || owed appsettings || owed notify || owed loginitem; then
  for tool in open pbcopy pbpaste; do command -v "$tool" > /dev/null 2>&1 || refuse "$tool is not installed"; done
fi
if owed preserveappadmitted || owed appsetup || owed app || owed appaccess || owed appcounts || owed appsettings || owed notify || owed loginitem; then
  ! pgrep -f 'preserve.app/Contents/MacOS/preserve-app' > /dev/null 2>&1 || refuse "preserve's app is running: quit it first (the drive symbol in the menu bar, Quit)"
fi
if [ "$NEED_PKG" = 1 ]; then
  if pgrep -f 'pledge serve' > /dev/null 2>&1; then
    # Of which account: pgrep without -u sees every account's processes, and a serve of another account is no serve of this
    # terminal's, so ending it means logging that account out (its serve is a launch agent of its session).
    serving=''
    for serving_uid in $(ps -axo uid=,command= 2> /dev/null | awk '$2 ~ /\/pledge$/ && $3 == "serve" { print $1 }' | sort -u); do
      serving=${serving:+$serving, }$(id -un "$serving_uid" 2> /dev/null || echo "uid $serving_uid")
    done
    refuse "a pledge serve is running${serving:+ in the account $serving} (pgrep -fl 'pledge serve'): end it first; one that is not of the account you are in is ended by logging that account out (Apple menu, Log Out), since its serve is a launch agent of its own session (crates/p-ledge/mac/person/site-account.sh pause-other)"
  fi
  for there in "${SESSION_ROOT:-}/usr/local/libexec/pledge" "${SESSION_ROOT:-}/usr/local/bin/pledge" "${SESSION_ROOT:-}/Applications/pledge.app" \
    "${SESSION_ROOT:-}/Applications/preserve.app"; do
    [ ! -e "$there" ] || refuse "$there is there: pledge is installed already; sudo sh /usr/local/libexec/pledge/uninstall.sh first"
  done
  git -C "$ROOT" tag --points-at HEAD --list 'release-*' > "$WORK/tags" 2> /dev/null
  pick "$WORK/tags" "release tags on this commit" \
    || refuse "no tag release-* is on this commit, or none was chosen: the session runs the release's package (doc/mvp-install.md, section 2)"
  TAG=$PICKED
  PKG=$HOME/procession-archives/$TAG/mac/release/procession-$TAG-arm64.pkg
  [ -f "$PKG" ] && [ -r "$PKG" ] || refuse "$PKG is not there: ci/package/build-mac.sh and sign-mac.sh make it (doc/mvp-install.md, section 2)"
fi
if [ "$NEED_PKG$SIGNS" != 00 ]; then
  security find-identity -v -p codesigning > "$WORK/keychain" 2>&1
  developer_identities "$WORK/keychain" > "$WORK/developer"
  pick "$WORK/developer" "Developer ID Application identities" \
    || refuse "no Developer ID Application identity was found or chosen: security find-identity -v -p codesigning"
  IDENTITY=${PICKED%% *}
  TEAM=$(team_of "${PICKED#* }")
  [ -n "$TEAM" ] || refuse "the identity's name ends in no team of ten characters"
fi
if [ "$NEED_PKG" = 1 ]; then
  if kept_holder_profile; then
    PROFILE=$PICKED
  else
    echo "macOS may ask now whether Terminal may access the Downloads folder." >&2
    downloaded_profiles | awk -v want="$TEAM.$HOLDER_ID" '$1 == want' | cut -d ' ' -f 2- > "$WORK/profiles"
    if [ -s "$WORK/profiles" ]; then
      pick "$WORK/profiles" "profiles of the key holder in Downloads" || refuse "no profile was chosen"
      PROFILE=$PICKED
    else
      printf 'No profile of the key holder is at %s or in Downloads: the file build-mac.sh and sign-mac.sh were given.\nType its full path, or drag the file here, then return: ' "$KEPT_PROFILE" >&2
      read -r PROFILE || PROFILE=''
      PROFILE=$(printf '%s' "$PROFILE" | sed -e 's/\\\(.\)/\1/g' -e 's/ *$//')
      [ -f "$PROFILE" ] || refuse "no profile of the key holder"
    fi
  fi
fi

echo
print_list
[ "$NO_BACKUP" = 0 ] || echo "The bundle states no backup: preserve's key is not shown by this session."
[ "$VPN_LEFT" = 0 ] || echo "NOT run by this session: pledge's app and the VPN. The site's administrator cannot enrol you during it; the property stays owed."
[ "$PASSWORD_BEFORE" = 0 ] || echo "NOT run by this session: preserve's app at setup. This Mac's repository password was made before, and it is shown once."
if [ "$NO_TARGET" = 1 ]; then
  cat <<'WORDS'
NOT run by this session: preserve's first backup and restore. Your pledge keeps no backup target. To show it, on this Mac:
install this release's package (doc/mvp-install.md, section 2), run `pledge setup` with the site's bundle, send the
enrolment file to the administrator, wait until the administrator has run `person enrol --in-person` and the bound key's
line is in the account at the provider (by the site's converge, or by hand where none reaches it), take the package away (sudo sh /usr/local/libexec/pledge/uninstall.sh: keys and state stay), then run the session.
WORDS
fi
# What the Mac lacks for the sweep, said while the person can still say no. Nothing is installed.
if owed sweep; then
  command -v restic > /dev/null 2>&1 \
    || echo "For the sweep: no restic on the PATH, so its step reserve-engine says SKIPPED and the sweep stays owed."
  { cargo fmt --version && cargo clippy --version; } < /dev/null > /dev/null 2>&1 \
    || echo "For the sweep: rustfmt or clippy is missing, so steps of it will be red: rustup component add rustfmt clippy"
fi
if [ -n "$BUNDLE" ]; then
  # pledge setup asks for the code of the bundle again (setup-run.sh) and refuses a bundle whose time has passed.
  ends=$(sed -n 's/^expires //p' "$WORK/facts" | head -n 1)
  echo "The setup will ask you for the one-time code of the bundle ${BUNDLE##*/}: have it at hand, typed as the administrator gave it."
  if [ -z "$ends" ]; then echo "The bundle's end time cannot be read."
  elif [ "$(printf '%s\n%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$ends" | sort | head -n 1)" = "$ends" ]; then
    echo "The bundle ended at $ends (UTC): pledge refuses it. Ask the administrator for a new invitation before you go on."
  else echo "The bundle ends at $ends (UTC); pledge refuses it after that."
  fi
fi
echo
if [ -n "$OWED" ] && [ "$OWED" != " holder" ]; then
  printf 'Go on? Type y and return: '
  answer=''
  read -r answer <&3 || answer=''
  [ "$answer" = y ] || refuse "not gone on"
fi

# -- the record ------------------------------------------------------------------------------------------------------------------
RECORD=$RECORDS/session-$COMMIT-$(date -u +%Y%m%dT%H%M%SZ).log
[ ! -e "$RECORD" ] || refuse "$RECORD is there already: start again"
( umask 077; : > "$RECORD" ) || refuse "cannot write $RECORD"
STAMP=$(date -u +%Y%m%dT%H%M%SZ)

FAILS=0 NOW='' PART_RC=0
: > "$WORK/results"
: > "$WORK/not-run"

note() { printf '%s\n' "$*" >> "$RECORD"; }
say() { note "$*"; printf '%s\n' "$*"; }
redact() {
  if [ -n "$TEAM" ]; then sed -e "s/$TEAM/<team>/g" -e "s/$IDENTITY/<identity>/g"; else cat; fi
}

# verdicts RECORD: each step's result as the part's record says it.
verdicts() {
  if grep -Eq '^== (result|summary)' "$1"; then
    awk '/^== (result|summary)/ { on = 1; next } /^the record, to send back:$/ { on = 0 } on' "$1"
  else
    grep -E '^(ok  |DIFFERS|to see|STOP|differs:|HEAD:|all checks|a check differed|every step)' "$1"
  fi
}

# part NAME PREFIX COMMAND...: runs a part with the terminal on its input and output, and takes its steps' results from the
# records it wrote. PART_RC is its exit status.
part() {
  NOW=$1 prefix=$2
  shift 2
  say ""
  say "== $NOW"
  # Some scripts name their record by the second and refuse one that is there.
  sleep 1
  ls "$RECORDS" > "$WORK/before"
  "$@"
  PART_RC=$?
  case $PART_RC in 0) word="as expected" ;; 2) word="NOT RUN (it could not start)" ;; *) word="DIFFERS (exit $PART_RC)" ;; esac
  say "$NOW: $word"
  printf '%s: %s\n' "$NOW" "$word" >> "$WORK/results"
  [ "$PART_RC" = 0 ] || FAILS=$((FAILS + 1))
  ls "$RECORDS" | grep "^$prefix-" | while IFS= read -r f; do
    grep -qxF "$f" "$WORK/before" && continue
    note "its record: $RECORDS/$f"
    verdicts "$RECORDS/$f" | redact | sed 's/^/  | /' >> "$RECORD"
  done
  # This session's own record of preserve's first backup, which the switch's lines below rest on.
  if [ "$prefix" = first-backup ]; then
    FIRST_RECORD=$(ls "$RECORDS" | grep "^first-backup-.*\.log$" | while IFS= read -r f; do
      grep -qxF "$f" "$WORK/before" || printf '%s\n' "$RECORDS/$f"
    done | tail -n 1)
  fi
  NOW=''
}

not_run() {
  say "NOT RUN: $1: $2"
  printf '%s: %s\n' "$1" "$2" >> "$WORK/not-run"
  FAILS=$((FAILS + 1))
}

# -- the full sweep ------------------------------------------------------------------------------------------------------------
SWEEP_TMP='' SWEEP_LOGS=''
# keep_sweep_logs: the steps' logs go from the sweep's temporary directory to the records, and the directory away.
keep_sweep_logs() {
  [ -n "$SWEEP_TMP" ] || return 0
  if [ -d "$SWEEP_TMP/sweep" ] && ! { mkdir -p "$SWEEP_LOGS" && cp "$SWEEP_TMP/sweep/"* "$SWEEP_LOGS/"; }; then
    say "the sweep's logs could not be copied: they are in $SWEEP_TMP/sweep"
  else
    rm -rf "${SWEEP_TMP:?}"
  fi
  SWEEP_TMP=''
}

# sweep_steps RECORD: one line a step, from the lines sweep.sh prints for it: `NAME ran`, `NAME red N` or `NAME skipped WHY`.
# The first line it prints is the commit's, which is passed over.
sweep_steps() {
  awk '!on { if ($0 == "== the output of ci/sweep/sweep.sh") on = 1; next }
       !past { past = 1; next }
       /^[a-z0-9-]+ exit [0-9]+/ { n = $3; sub(/:.*/, "", n); if (n == "0") print $1, "ran"; else print $1, "red", n; next }
       /^[a-z0-9-]+ SKIPPED: / { name = $1; sub(/^[a-z0-9-]+ SKIPPED: /, ""); print name, "skipped", $0 }' "$1"
}

# sweep_summary RECORD STATUS TOOK: the record's summary. 0 where the sweep ran steps, exited 0 and none differs. It runs in a
# subshell: its output is turned into a file, and a signal's words are for the terminal.
sweep_summary() {
  red=0 ran=0 unshown=''
  sweep_steps "$1" > "$WORK/steps"
  echo "== summary"
  while IFS=' ' read -r name what rest; do
    case $what in
      ran) ran=$((ran + 1)); echo "$name: as expected" ;;
      red)
        red=$((red + 1))
        if [ -f "$SWEEP_LOGS/$name.log" ]; then echo "$name: differs (exit $rest); its log: $SWEEP_LOGS/$name.log"
        else echo "$name: differs (exit $rest); the sweep's output above says why"
        fi ;;
      skipped)
        echo "$name: SKIPPED, not shown: $rest"
        printf "the sweep's step %s: SKIPPED: %s\n" "$name" "$rest" >> "$WORK/not-run"
        [ "$name" = linux-check ] || unshown="${unshown:+$unshown, }$name" ;;
    esac
  done < "$WORK/steps"
  # A step that passed may hold a test that did not run.
  for f in "$SWEEP_LOGS"/*.log; do
    [ ! -f "$f" ] || { name=${f##*/}; grep '^SKIPPED' "$f" | sed "s/^/inside ${name%.log}, not shown: /"; }
  done
  echo "took: $3 seconds"
  if [ "$2" != 0 ] && [ "$red" = 0 ]; then echo "the sweep: differs: it exited $2, and no step says why"
  elif [ "$ran$red" = 00 ]; then echo "the sweep: differs: no step of it ran"
  elif [ "$red" != 0 ]; then echo "$red of its steps differ"
  elif [ -n "$unshown" ]; then echo "no step differs; not shown: $unshown"
  else echo "every step as expected, or to see"
  fi
  [ "$2" = 0 ] && [ "$red" = 0 ] && [ "$ran" != 0 ]
}

# full_sweep: sh ci/sweep/sweep.sh on the checkout, with nobody and nothing on its input. What it prints goes to the terminal
# and, as it comes, to its own record. 0 where no step differs, 1 where one does, 2 where it could not start.
full_sweep() {
  log=$RECORDS/sweep-$STAMP.log
  SWEEP_LOGS=$RECORDS/steps-of-sweep-$STAMP
  ( umask 077; : > "$log" ) || return 2
  # A short name: the tests bind Unix sockets below it, and a socket's path has about 100 bytes.
  SWEEP_TMP=$(mktemp -d /tmp/hs.XXXXXX) || { SWEEP_TMP=''; return 2; }
  awake=''
  ! command -v caffeinate > /dev/null 2>&1 || awake="caffeinate -i"
  say "nobody is needed; its time is $(sweep_time)"
  say "its output, as it comes, is in $log"
  (
    echo "the full sweep, with nobody"
    echo "commit of this checkout: $HEAD_COMMIT"
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "== the output of ci/sweep/sweep.sh"
  ) >> "$log"
  start=$(date +%s)
  rm -f "$WORK/sweep.rc"
  # tee ignores the signals: it ends when the sweep, which ends on them, has cleaned up and closed its output.
  {
    (
      cd "$ROOT" || exit 2
      if [ "${START_LC_ALL+set}" = set ]; then LC_ALL=$START_LC_ALL; export LC_ALL; else unset LC_ALL; fi
      TMPDIR=$SWEEP_TMP
      export TMPDIR
      $awake sh ci/sweep/sweep.sh
    )
    echo "$?" > "$WORK/sweep.rc"
  } < /dev/null 2>&1 | ( trap '' HUP INT TERM; exec tee -a "$log" )
  took=$(($(date +%s) - start))
  status=$(cat "$WORK/sweep.rc" 2> /dev/null)
  keep_sweep_logs
  ( sweep_summary "$log" "${status:-unknown}" "$took" ) > "$WORK/summary"
  result=$?
  cat "$WORK/summary" >> "$log"
  cat "$WORK/summary"
  return "$result"
}

finish_record() {
  say ""
  say "== result"
  say "commit: $HEAD_COMMIT; candidate $RC_NO${TAG:+; release $TAG}"
  say "per property, as measured before the run:"
  while IFS= read -r line; do say "$line"; done < "$WORK/list"
  if [ -s "$WORK/results" ]; then
    say "the parts that ran:"
    while IFS= read -r line; do say "  $line"; done < "$WORK/results"
  fi
  say "not shown:"
  while IFS= read -r line; do say "  $line"; done < "$WORK/not-run"
  [ "$NO_BACKUP" = 0 ] || say "  preserve's bound key: the bundle states no backup"
  ! owed holder || say "  the key holder: a run of its own (crates/p-ledge/mac, sh hand-test/run.sh)"
  say "  the VPN profiles: at a site's first dial"
  [ "$RC_NO" = 2 ] || say "  that person enrol --in-person shows the fingerprint of preserve's key, and that preserve's first backup logs in with it"
  [ "$RC_NO" = 2 ] || say "  preserve's app with a backup to show: the second candidate's"
  [ "$PASSWORD_BEFORE" = 0 ] || say "  preserve's app at setup: this Mac's repository password was made before"
  say "  what a person sees of pledge's app as the package installs it (its looks run a build of the checkout)"
  [ "$RC_NO" = 2 ] || say "  preserve on a Mac: the second candidate's"
  [ "$NO_TARGET" = 0 ] || say "  preserve's first backup and restore: your pledge keeps no backup target"
  [ "$RC_NO" = 1 ] || say "  of preserve's questions: the prompt leaving after 60 seconds or after Ctrl-C"
  if [ -n "$(left)" ]; then
    FAILS=$((FAILS + 1))
    say "STILL THERE (sh ci/hand-test/session.sh --undo):"
    left | while IFS= read -r line; do say "  $line"; done
  else
    say "nothing of a part is left"
  fi
}

# switch_lines: where this session's own record of preserve's first backup shows what the switch rests on (the site's path
# answered wrong-password, first, account and refusals as expected, for this commit), the commands of the steps after the
# session (doc/adr/a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it.md, section 3). Else
# nothing: the session names the switch only where it can show that much, and asks the person nothing.
switch_lines() {
  [ "$RC_NO" = 2 ] && [ -n "$FIRST_RECORD" ] && [ -f "$FIRST_RECORD" ] || return 0
  for p in first account refusals; do grep -qx "$p: as expected" "$FIRST_RECORD" || return 0; done
  grep -qx "the site's path, read only with your own target: wrong-password" "$FIRST_RECORD" || return 0
  [ "$(sed -n 's/^commit: //p' "$FIRST_RECORD" | tail -n 1)" = "$HEAD_COMMIT" ] || return 0
  say ""
  say "This Mac can be switched from Atticus to preserve in the repository at the site's path (once, and not to be undone: Atticus's key is deleted)."
  say "Then, install this release's package for keeps, in Terminal: sudo installer -pkg $PKG -target /"
  say "Then give preserve Full Disk Access again (this session's removal of the package reset it): System Settings, Privacy and Security, Full Disk Access, add /usr/local/bin/preserve. Without it the switch stops before it changes anything."
  say "Last, once Atticus's backups and prune are off (the provider's snapshot is asked for by the script): cd $ROOT && sh crates/p-reserve/mac/hand-test/switch-run.sh"
}

# leave CODE: the last line is the record's path; where a work directory of a hand script is left, a line for each after it.
leave() {
  trap - EXIT
  rm -rf "${WORK:?}"
  switch_lines
  say "the record, to send back:"
  say "$RECORD"
  work_dirs_left | while IFS= read -r line; do say "$line"; done
  exit "$1"
}

interrupted() {
  trap '' HUP INT TERM
  say ""
  say "INTERRUPTED${NOW:+ in: $NOW}"
  printf '%s: interrupted; what came after it did not run\n' "${NOW:-the session}" >> "$WORK/not-run"
  FAILS=$((FAILS + 1))
  keep_sweep_logs
  finish_record
  leave 1
}
trap interrupted HUP INT TERM

note "the hand session at a release candidate"
note "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
note "commit: $HEAD_COMMIT; candidate $RC_NO${TAG:+; release $TAG}"
if command -v sw_vers > /dev/null 2>&1; then note "macOS: $(sw_vers -productVersion) ($(sw_vers -buildVersion))"; fi
note "uname: $(uname -srm)"
[ "$ANY_OS" = 0 ] || note "NOT A MAC: --any-os was given; this record shows nothing of a Mac"
print_list >> "$RECORD"
[ "$VPN_LEFT" = 0 ] || not_run "pledge's app and the VPN" "the site's administrator cannot enrol the person during this session (answered at the question before the list)"

if [ -z "$OWED" ] || [ "$OWED" = " holder" ]; then
  finish_record
  [ "$FAILS" = 0 ] || leave 1
  leave 0
fi

# -- 1: what needs nobody ----------------------------------------------------------------------------------------------------------
say ""
say "== first part: nobody is needed (the builds and the Mac's own tests); a bell rings at its end"

# build NAME CARGO-ARGUMENTS...: into the one target directory of the checkout, so that no part builds while a person waits.
build() {
  name=$1
  shift
  say "building for $name: cargo build $*"
  if (cd "$ROOT" && cargo build "$@" --target-dir "$TARGET") < /dev/null > "$WORK/build.log" 2>&1; then return 0; fi
  tail -n 20 "$WORK/build.log" | redact | tee -a "$RECORD"
  return 1
}

IDENTITY_OK=0 CONTROL_OK=0 WINDOW_OK=0 APPROVAL_OK=0 HELPER_OK=0 BOUND_OK=0 FIRST_OK=0 APP_OK=0
if [ -n "$WINDOW_STEPS" ]; then
  if build "the window" -p p-ledge --example dialog-ask; then WINDOW_OK=1; else not_run "the window" "its build failed"; fi
fi
if [ "$APPROVAL" = 1 ]; then
  if build "the approval" --release -p p-ledge --example ask-pledge; then APPROVAL_OK=1; else not_run "the approval" "its build failed"; fi
fi
if [ "$HELPER" = 1 ]; then
  if build "the snapshot helper" -p p-reserve --features engine-rustic --bin preserve --example helper-drive; then HELPER_OK=1
  else not_run "the snapshot helper" "its build failed"
  fi
fi
if [ -n "$FIRST_OWED" ]; then
  if build "preserve's first backup" -p p-reserve --features engine-rustic --bin preserve \
    && build "preserve's first backup" -p p-reserve-core --features engine-rustic --example mac-probe; then FIRST_OK=1
  else not_run "preserve's first backup and restore" "its build failed"
  fi
fi

if [ "$BOUND" = 1 ]; then
  if build "the bound key service" -p p-ledge --example bound-drive; then BOUND_OK=1
  else not_run "the bound key service" "its build failed"
  fi
fi

# swift_tests: `make test` on a copy of the sources and the pages the tests read, so that the checkout stays as it is.
swift_tests() {
  log=$RECORDS/mac-tests-$STAMP.log
  mkdir -p "$WORK/swift/mac" || return 2
  for f in "$ROOT"/crates/p-ledge/mac/*; do
    case ${f##*/} in build|hand-test) ;; *) cp -R "$f" "$WORK/swift/mac/" || return 2 ;; esac
  done
  [ ! -d "$ROOT/crates/p-ledge/doc" ] || cp -R "$ROOT/crates/p-ledge/doc" "$WORK/swift/doc" || return 2
  { echo "HEAD: $HEAD_COMMIT"; echo "+ make -C mac test"; } > "$log"
  make -C "$WORK/swift/mac" test < /dev/null >> "$log" 2>&1
  status=$?
  if [ "$status" = 0 ]; then
    printf '== summary\nmake test: as expected\nevery step as expected, or to see\n' >> "$log"
    return 0
  fi
  tail -n 20 "$log"
  printf '== summary\nmake test: differs: it exited %s\n' "$status" >> "$log"
  return 1
}
! owed swift || part "the Swift tests" mac-tests swift_tests
! owed pty || part "the terminal tests" pty sh "$HERE/pty-check.sh"
! owed sftp || part "preserve over ssh" sftp sh "$RESERVE_HAND/sftp-run.sh" --commit "$HEAD_COMMIT" --target-dir "$TARGET" --log "$RECORDS/sftp-$STAMP.log"
# pledge's app: the build and the front ends' checks, which need nobody. Where only the look is owed it builds all the
# same, so that the person does not wait.
if owed pledgeappbuild || owed pledgeapp; then
  part "pledge's app: build and checks" pledge-app sh "$PLEDGE_HAND/app-run.sh" --phase build --target-dir "$TARGET"
  [ "$PART_RC" != 0 ] || APP_OK=1
fi
# Last: the tests above build the same programs with the tests' features into the same directory, and what is signed and
# served in the second part is what these two build.
if owed identity; then
  part "identity: build" identity sh "$PLEDGE_HAND/identity-run.sh" --phase build --target-dir "$TARGET"
  [ "$PART_RC" != 0 ] || IDENTITY_OK=1
fi
if owed control; then
  part "control: build" control sh "$PLEDGE_HAND/control-run.sh" --phase build --target-dir "$TARGET"
  [ "$PART_RC" != 0 ] || CONTROL_OK=1
fi

# -- 2: with the person ------------------------------------------------------------------------------------------------------------
# wait_return WORDS: until the person presses return.
wait_return() {
  printf '%s' "$1"
  read -r _ <&3 || return 1
}

INSTALLED=0
if [ "$MINUTES" != 0 ]; then
  say ""
  printf '\a'
  say "== second part: you are needed now, about $MINUTES minutes (estimates): $PARTS."
  wait_return "Press return when you are at the Mac: " || interrupted
  if [ "$NEED_PKG" = 1 ]; then
    say "The password of sudo, once; it may ask again at the removal."
    sudo -v < "$TTY" || say "sudo gave no leave now: the installation asks again"
  fi
  if [ "$SIGNS" = 1 ]; then
    say "Where the keychain asks for its password during a signature: Allow, never Always Allow."
  fi
  if [ "$IDENTITY_OK" = 1 ]; then
    part "identity: signatures" identity sh "$PLEDGE_HAND/identity-run.sh" --phase sign --identity "$IDENTITY" --target-dir "$TARGET"
    [ "$PART_RC" = 0 ] || IDENTITY_OK=0
  fi
  if [ "$CONTROL_OK" = 1 ]; then
    part "control: signatures" control sh "$PLEDGE_HAND/control-run.sh" --phase sign --identity "$IDENTITY" --target-dir "$TARGET"
    [ "$PART_RC" = 0 ] || CONTROL_OK=0
  fi
  if [ "$NEED_PKG" = 1 ]; then
    part "the package: installation" package sh "$PLEDGE_HAND/package-run.sh" --phase install \
      --tag "$TAG" --package "$PKG" --team "$TEAM" --holder-profile "$PROFILE"
    # A part of the package that stops takes the package away; one that only differed leaves it installed.
    if installed; then
      INSTALLED=1
      ! owed package || part "the package: checks" package sh "$PLEDGE_HAND/package-run.sh" --phase checks
      installed || INSTALLED=0
    fi
  fi
  # Before any part makes a key: a part of the package that stops takes the package away.
  if owed appadmitted; then
    if [ "$INSTALLED" = 1 ]; then
      part "the installed app against the release's pledge" package sh "$PLEDGE_HAND/package-run.sh" --phase app
      installed || INSTALLED=0
    else
      not_run "the installed app against the release's pledge" "the package is not installed"
    fi
  fi
  if owed preserveappadmitted; then
    if [ "$INSTALLED" = 1 ]; then
      part "preserve's installed app against the release's pledge" package sh "$PLEDGE_HAND/package-run.sh" --phase preserve-app
      installed || INSTALLED=0
    else
      not_run "preserve's installed app against the release's pledge" "the package is not installed"
    fi
  fi
  # Nobody is asked anything by this part but the keychain; it needs the installed package, so it runs here. What it left
  # is undone at once: it may be a stopped pledge serve.
  if [ "$BOUND_OK" = 1 ]; then
    if [ "$INSTALLED" = 1 ]; then
      part "the bound key service" bound sh "$PLEDGE_HAND/bound-run.sh" --team "$TEAM" --identity "$IDENTITY" \
        --target-dir "$TARGET" --log "$RECORDS/bound-$STAMP.log"
      [ ! -e "$BOUND_WORK" ] || part "the bound key service: undo" bound sh "$PLEDGE_HAND/bound-run.sh" --undo
    else
      not_run "the bound key service" "the package is not installed"
    fi
  fi
  if [ "$SETUP" = 1 ]; then
    if [ "$INSTALLED" = 1 ]; then
      part "the setup" setup sh "$PLEDGE_HAND/setup-run.sh" --tag "$TAG" --bundle "$BUNDLE"
      if [ -e "$RECORDS/setup.state" ]; then part "the setup: undo" setup sh "$PLEDGE_HAND/setup-run.sh" --undo; fi
    else
      not_run "the setup" "the package is not installed"
    fi
  fi
  if [ "$APPROVAL_OK" = 1 ]; then
    if [ "$INSTALLED" = 1 ]; then
      part "the approval" installed-approval sh "$PLEDGE_HAND/run.sh" --installed --steps "$APPROVAL_STEPS"
      if [ -e "$RECORDS/installed-approval.state" ]; then part "the approval: undo" installed-approval sh "$PLEDGE_HAND/run.sh" --undo; fi
    else
      not_run "the approval" "the package is not installed"
    fi
  fi
  if [ "$WINDOW_OK" = 1 ]; then
    part "the window, steps $WINDOW_STEPS" window sh "$PLEDGE_HAND/window-run.sh" --steps "$WINDOW_STEPS" --target-dir "$TARGET"
    [ ! -e "$RECORDS/window.state" ] || part "the window: undo" window sh "$PLEDGE_HAND/window-run.sh" --undo
  fi
  if [ "$HELPER_OK" = 1 ]; then
    if [ "$INSTALLED" = 1 ]; then
      part "the snapshot helper" helper sh "$RESERVE_HAND/helper-run.sh" --commit "$HEAD_COMMIT" --team "$TEAM" \
        --identity "$IDENTITY" --target-dir "$TARGET" --log "$RECORDS/helper-$STAMP.log"
    else
      not_run "the snapshot helper" "the package is not installed"
    fi
  fi
  if [ "$FIRST_OK" = 1 ]; then
    if [ "$INSTALLED" = 1 ]; then
      part "preserve's first backup and restore" first-backup sh "$RESERVE_HAND/first-backup-run.sh" --only "$FIRST_OWED" \
        --team "$TEAM" --identity "$IDENTITY" --target-dir "$TARGET"
      # It changes the person's own preserve: put back before the package goes.
      [ ! -e "$RECORDS/first-backup.state" ] || part "preserve's first backup: undo" first-backup sh "$RESERVE_HAND/first-backup-run.sh" --undo
    else
      not_run "preserve's first backup and restore" "the package is not installed"
    fi
  fi
  # With the administrator at hand, as the VPN profiles' own run needs (crates/p-ledge/doc/vpn-on-a-mac.md): the installed app
  # takes the certificate and retires the key in this run's place of the command line.
  if owed pledgeappvpn; then
    if [ "$INSTALLED" = 1 ]; then
      part "pledge's app and the VPN" vpn sh "$PLEDGE_HAND/vpn-run.sh" --app --tag "$TAG"
      [ ! -e "$RECORDS/vpn.state" ] || part "pledge's app and the VPN: undo" vpn sh "$PLEDGE_HAND/vpn-run.sh" --undo
    else
      not_run "pledge's app and the VPN" "the package is not installed"
    fi
  fi
  if [ -e "$RECORDS/package.state" ]; then
    if keys_left; then
      not_run "the package: removal" "keys of a part are left, and only the installed package can retire them"
    else
      part "the package: removal" package sh "$PLEDGE_HAND/package-run.sh" --phase remove
    fi
  fi
  # After the package is gone: this part runs a build of the checkout, and no installed pledge is to be about.
  if owed pledgeapp; then
    if [ "$APP_OK" = 1 ]; then
      part "pledge's app" pledge-app sh "$PLEDGE_HAND/app-run.sh" --phase look --target-dir "$TARGET"
      [ ! -e "$RECORDS/pledge-app.state" ] || part "pledge's app: undo" pledge-app sh "$PLEDGE_HAND/app-run.sh" --undo
    else
      not_run "pledge's app" "its build or its checks failed"
    fi
  fi
  if [ "$HELPER_OK" = 1 ] && [ -e "$HELPER_WORK" ]; then
    say ""
    say "One thing no script can do: in System Settings, Privacy and Security, Full Disk Access, remove the entry of"
    say "$HELPER_WORK/bin/preserve (and of preserve's helper, if you added it). Then press return."
    wait_return "" || interrupted
  fi
  say ""
  say "You are no longer needed."
fi

# -- 3: what needs nobody ------------------------------------------------------------------------------------------------------------
if [ "$IDENTITY_OK" = 1 ]; then
  part "identity: checks" identity sh "$PLEDGE_HAND/identity-run.sh" --phase check --target-dir "$TARGET"
fi
if [ "$CONTROL_OK" = 1 ]; then
  part "control: checks" control sh "$PLEDGE_HAND/control-run.sh" --phase check --target-dir "$TARGET"
fi
if [ "$HELPER_OK" = 1 ] && [ "$INSTALLED" = 1 ] && [ ! -e "$RECORDS/package.state" ]; then
  gone=''
  for f in "/Library/LaunchDaemons/$SNAPSHOT_ID.plist" /usr/local/libexec/preserve "/private/var/db/$SNAPSHOT_ID" "/private/var/run/$SNAPSHOT_ID"; do
    [ ! -e "${SESSION_ROOT:-}$f" ] || gone="$gone $f"
  done
  if [ -z "$gone" ]; then
    say "after the removal, the snapshot helper's files are gone"
    echo "the snapshot helper's files after the removal: as expected" >> "$WORK/results"
  else
    say "DIFFERS: after the removal there is still:$gone"
    echo "the snapshot helper's files after the removal: DIFFERS:$gone" >> "$WORK/results"
    FAILS=$((FAILS + 1))
  fi
fi
# The parts that keep something after a good run, and whatever a part that stopped left behind. Keys and a package that
# are left need the person: finish_record names them.
if [ -n "$(left)" ]; then
  say ""
  say "== the undo of what is left"
  undo_unattended
fi
# Last: nobody is needed any more, and nothing of a part is built, signed or installed that it could disturb.
if owed sweep; then
  part "the full sweep" sweep full_sweep
fi

finish_record
[ "$FAILS" = 0 ] || leave 1
leave 0
