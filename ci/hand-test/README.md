# Hand checks that need a Mac

*Runbook.*

A hand check here is one script with its checks, an `--undo` and one record, run
by the operator on a Mac. The record lands in
`~/procession-archives/hand-checks/`. What a script cannot show is said at the
top of the script itself. The checks of `p-ledge` that have a page of their own
are in `crates/p-ledge/mac/hand-test/`.

## The one session at a release candidate

What only a Mac can show is gathered into one command, run on the
Mac, in Terminal of the logged-in session, from the root of the checkout on the
candidate, once the candidate's release and package are made. That is three
commands before it, from the same directory, which find their values themselves:
the release (`doc/mvp-install.md`, section 4, "From a release"), then the Mac
archive and the signed package (section 2). The session finds its own values
too; the key holder's profile it takes where the build scripts' values name it:

```
git switch --detach agent/main && sh ci/package/release.sh
sh ci/package/build-mac.sh
sh ci/package/sign-mac.sh
```

Then the session:

```
sh ci/hand-test/session.sh
sh ci/hand-test/session.sh --undo
```

`--rc 2` adds preserve on a Mac, for the second candidate, with whom pledge's
bound key service serves (`crates/p-ledge/mac/hand-test/bound-run.sh`, which
asks nobody) and that preserve's bound key is not on `agent.sock` (in the
setup). `--list` prints only the list and changes nothing.

The script lists each property as owed or covered. A property is covered while
its code is as it was at the commit of its newest clean record in
`~/procession-archives/hand-checks/`; a change of a hand script or page asks for
no new run by a person (the full sweep, below, tests the scripts and needs
nobody). It says for how many minutes a person is needed (estimates), asks
once whether to go on (where pledge's app and the VPN are owed, one question before that: whether the
site's administrator can enrol you during the session; if not, that part is NOT RUN, stays owed, and
its minutes are not counted), runs what needs nobody, rings, runs the one block that
needs the person, then again what needs nobody, and last the full sweep. The record,
`session-` with the commit and the time, has each property, each step's result
and what was not shown; its path is the last line: send that file back. Where a
work directory of a hand script is left on the Mac, a line for each follows it,
`LEFT:` with the directory and the command that removes it; a refusal and
`--undo` end with the same lines. The
parts' own records stay beside it, since the next session measures against them.
The VPN profiles are not part of it: they are shown at a site's first dial.

### The key holder: a whole run, or a limited one on top of it

The property `holder` is shown by the first signed run of the key holder, which has a run of its own and is not part of the
session (`sh hand-test/run.sh` in `crates/p-ledge/mac`, about 70 minutes of a person: its two whole runs took 67 and 75). A
whole record is clean where it has `differences: 0` and no `STOPPED:` or `NOT DONE` line and no step that differs or stopped
(a run that stops writes its result block too). Where
only some of the holder's files changed since the newest clean whole record, the list says `owed above for steps ...` and
the command `sh hand-test/run.sh --steps 20,21,22`, with the minutes of a person (an estimate: six for the signatures and the
keys, one for each step). The table `crates/p-ledge/mac/hand-test/holder-steps.table` gives the steps for each file; a file
it does not name asks for the whole run. A limited record (`holder-steps-<time>.log`, with the line `steps: LIST`) counts only
on top of the newest clean whole record W, at B: its commit descends from B, the holder's paths do not change from its commit
to HEAD, its steps include those of every file changed since B, and none of its setup, named or undo steps differed or
stopped. Changes add up against W, never against another limited record. The run goes beside the installed package: it
looks for the holder of its own build only.

### A withdrawal while a request waits

The property `nothing_is_approved_after_a_withdrawal_a_block_or_the_delegations_end`
is shown in three places, and a person is asked only for the last:

- **The guest**, with the real programs: the sweep's step `probe-broker`, on
  Linux (`crates/p-robe/tests/stage2_broker.rs`). The real `page`, `pledge serve`
  and probe's service; a request waits in pledge's dialog, passed on by the broker
  or on `service.sock`; the person withdraws the delegation
  (`pledge agents withdraw`), or an administrator blocks the delegation key
  (`page block --key`). The dialog closes, the service hears refused, nothing is
  run or approved.
- **p-ledge's own tests**, in the workspace test round: a withdrawal or a block
  that arrives between pledge's checks and its signature.
- **A person at a Mac**: step 30a of the first approval
  (`crates/p-ledge/doc/first-approval-on-a-mac.md`), that the window and the
  system's prompt leave the screen at a withdrawal. The script withdraws, and
  asks one question. It adds about 1 minute to the approval, or takes about 3
  where it alone is owed and the run's keys are made for it (estimates for the
  person; the script's own part of that run takes 15 s against stand-ins).

No test lets a delegation reach its end while a request waits. A request under an
ended delegation is refused when it arrives (p-ledge's tests).

### The full sweep

The session runs `sh ci/sweep/sweep.sh` on the candidate's checkout, with
nobody. It is what shows the Mac side of the checks that name "the full sweep on
a Mac": the flow tests of the hand scripts on stock macOS, the step `mac-apps`
with the Mac's own `swift`, the Darwin branches of the code in the workspace
tests, and `package-mac-tests`. `--list` has it as a property with 0 minutes of a
person, owed where any file but a `.md` changed since its newest clean record,
and gives its unattended time as not known until a record holds one.

It runs last. Nobody is needed by then and the parts have ended (the package is
removed where no keys are left in it), and it builds into `target/` over the
programs they ran, so it disturbs none of them. The session builds nothing beside it; start no other build on the Mac while
it runs. It gets nothing on its input, a temporary directory of its own under
`/tmp` (the one of a person's session is too long for the tests' Unix sockets),
the locale the session was started with, and `caffeinate -i` where the Mac has
it, so that the Mac does not sleep for want of a person.

Its record is `sweep-` with the time, `.log`: what the sweep printed, then a
summary with a line for each step, and the time it took. The steps' logs are
kept in `steps-of-sweep-` with the same time, beside it. A red step is named
there with its log; it does not end the session. A step that says `SKIPPED` is
named with its reason, also under what the session's record lists as not shown,
and the sweep stays owed. The one exception is `linux-check`: it checks the code
for Linux, which the landing check does on Linux itself, so a Mac without that
Rust target still covers the sweep. A `SKIPPED` line inside a step that passed is
listed too, and does not keep it owed. A test of the workspace that skips itself
with a line the test runner holds back is not seen at all
(`ci/sweep/sweep.sh`, at its head, says which tests can on a Mac).

Beyond what the build needs (`doc/mvp-install.md`, section 2), the Mac needs for
the sweep:

- `rustfmt` and `clippy` (`rustup component add rustfmt clippy`; the build asks
  for a toolchain without them): without them the steps `fmt`, `clippy` and
  `clippy-sets` are red;
- `restic` on the `PATH`: without it the step `reserve-engine` says `SKIPPED`;
- room for the checkout's `target/`.

The session says which of the first two it does not find before it asks whether
to go on. It installs nothing.

### pledge's app and the other parts

pledge's app is a part of it (`crates/p-ledge/mac/hand-test/app-run.sh`), with two
properties: that it compiles on a Mac and the front ends' checks pass there,
which needs nobody, and what a person sees and does with it, about 6 minutes (an
estimate). The part builds the app from the checkout and runs it against a
`pledge` of the checkout with directories of its own, so it shows nothing of the
signed app in the package. What the release adds for the installed app has a
property of its own, about 2 minutes (an estimate): the release's `pledge` lets
the installed `pledge.app` in and drops its program signed ad hoc
(`package-run.sh --phase app`, run while the package is installed, before any part
makes a key). It is owed where the code that says who is let in changed. A change to `pledge`'s side of `control.sock` asks for
no new run: the sweep's step `mac-apps` checks that the two understand each
other. Its flow test starts a real `pledge` of the checkout, which has to be
built (`cargo build -p p-ledge --bin pledge`; the sweep's workspace build has
it).

preserve's app has a property of its own in either candidate, about 3 minutes (an
estimate): the release's `pledge` answers the installed `preserve.app`, drops
its program signed ad hoc, and its window is drawn on a Mac with no site
(`package-run.sh --phase preserve-app`). What a person
sees of it needs a backup to show, so it is the second candidate's, five
properties of `first-backup-run.sh`, about 50 minutes together (estimates):
`appsetup`, `app`, `appaccess`, `appcounts` (the files and size of the last
snapshot, and a backup of nothing, 5 minutes), `appsettings` (the folders, what
is left out, the schedule and the retention changed in the app, 15 minutes),
`notify` (the question for notifications, "First backup done", a list of excludes
that cannot be used, the lock screen, notifications refused, 10 minutes) and
`loginitem` (both apps register as login items at their first start and the
person switches them off, 5 minutes). The repository password is shown once in a
Mac's life: where it was made before, the session does not run `appsetup`, says
so, and the property stays owed.

A part that fails does not end the session where another can still run. Keys
that a part could not retire keep the package installed, and the record says
`STILL THERE`; `--undo` runs every part's undo. `ci/hand-test/tests/session-test.sh`
tests the flow against stand-ins on any system and shows nothing of a Mac.

Three parts sign test copies under preserve's identifier (the snapshot helper,
the bound key service, preserve's first backup). They remove them at every end;
a power loss or `kill -9` leaves them in the part's work directory, which the
session names then
(`doc/adr/a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks.md`).
Their tests on Linux, against stand-ins:
`crates/p-reserve/mac/hand-test/tests/helper-run-test.sh`,
`crates/p-ledge/mac/hand-test/tests/bound-run-test.sh` and
`crates/p-reserve/mac/hand-test/tests/first-backup-run-test.sh`.

preserve's first backup and restore
(`crates/p-reserve/mac/hand-test/first-backup-run.sh`) is the one part that runs
against the person's own pledge and preserve, because preserve's key and the
site's target are only there. Before the session, on that Mac: install the
release's package (`doc/mvp-install.md`, section 2), run `pledge setup` with the
site's bundle, send the enrolment file, wait until the administrator has run
`person enrol --in-person` and the bound key's line is in the account at the provider
(by the site's converge, or by hand where none reaches it), then take the package away
(`sudo sh /usr/local/libexec/pledge/uninstall.sh`: keys and state stay). Without
a backup target the session lists those properties as not shown. The part puts
back what it changes; the repository password and the test repository at the
provider stay. It writes only to that test repository: the site's path (the
target's `backup.path`, where the person's own repository lies) gets one
read-only look, and the test path is the same path with `-hand-test` added to its
last segment, in the same account. Where the test path holds a backup that is not
the test's, or cannot be read, the part stops before any write; where preserve's
daemon has a backup or prune running, it stops before it changes anything. Its
check of the provider's snapshots needs a snapshot taken after a backup of an
earlier run, so the first session leaves it owed; it goes by what the account's
own listing of `.zfs/snapshot` returns, and where the account does not see the
provider's snapshots (a storage box's sub-account perhaps) it prints one block for
the operator to run as the main account of the box from the host that writes the
site's own repository, and the plain `sftp` form to run from the Mac as the box's main account
(about 5 minutes, the day after). The quota of the account is
not asked: at a host of the site's own the site's probe shows it, and a storage box
has no quota per account. It also opens the
installed `preserve.app` against that preserve (above), puts a marker of its own
on the clipboard and takes only the length of what is there.

### The switch of a Mac to preserve in Atticus's repository

`crates/p-reserve/mac/hand-test/switch-run.sh` is not a part of the session: it is its
own script, run once per repository after the session, with the release's package
installed for keeps (`doc/adr/a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it.md`,
section 3; the order is point 5 of
`crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md`).
The session's last lines name its two commands (`sudo installer -pkg ... -target /`, then
`sh crates/p-reserve/mac/hand-test/switch-run.sh`) where this session's first backup record
shows `first`, `account` and `refusals` as expected and the site's path answering
`wrong-password`. The property is `adopted_repository_opens_only_for_preserve`:
after the adoption preserve's password alone lists the snapshots Atticus wrote, Atticus's next
start ends with its repository refusing its password, and preserve's first run adds no more
than what changed since Atticus's last snapshot. About 15 minutes of a person (an estimate): the
questions about Atticus's settings, the provider's snapshot, Atticus's password at preserve's
prompt, the dry run's list of what preserve would forget, and Atticus's refusal; the first run
needs nobody (it reads little where a parent is found, the whole home where none is). Before the
typed word `switch` nothing is changed at the provider and a stop starts preserve's launch
agent again; from it on a stop or an interruption says what was done and what is next, and the same
command goes on from there. The record is `~/procession-archives/hand-checks/switch-<time>.log`
and holds adopt's ids, the dry run's counts, the first run and the person's answers, no password
and no key. The property is not owed again by a change of code: the switch is once per
repository. Its flow test, against stand-ins:
`crates/p-reserve/mac/hand-test/tests/switch-run-test.sh`.

## A Mac whose site backup is new: from the release to the switch

For a Mac whose backup goes to a provider's SFTP box that a site states for its person, in the
repository the Mac's present program (Atticus) wrote, with a sub-account of the box for preserve
and Atticus writing through the box's main account until the switch. The site's own steps are on
the site's hand page for the Mac's backup, in two parts with a change of the site's model between
them; this list says where each of them falls. Nothing of it has run on a Mac; the minutes of a
person are estimates.

Unless a step says otherwise: on the Mac, in Terminal of the logged-in session (not over ssh), in
your own account, in the root of procession's checkout. Atticus stays installed and running
throughout; only step 17 switches its schedule and prune off.

**A Mac whose person has two sites** does not go by this list from step 8 on in one account. Each
site gets an account of its own, and the Mac's steps are the subcommands of
`sh crates/p-ledge/mac/person/site-account.sh` (its page: `crates/p-ledge/doc/a-site-per-account-on-a-mac.md`):
`check --other B` first, which prints the next command whole. The list below is then run for the site
that the daily account keeps. Every other account is logged out before the session (step 14) and
before every uninstall or install (steps 8, 13 and 15): an uninstall or install acts on the account in
front only, so another account's serve and holder would go on running from programs that are
gone; the package's `preinstall` and `uninstall.sh` refuse and name such an account (not verified on a Mac). `sh crates/p-ledge/mac/person/site-account.sh pause-other B` checks that account B has no
session and that no `pledge serve` runs on the Mac; there is no resume, the next login of B is it.

**Before the first command: what this account already holds** (checks 1 to 4, read only, nothing
changes; about 3 minutes; write down what each prints, and give it to the mayor where a line below
says stop). They tell whether step 10 will be a first setup or be refused, and whether an older
`pledge serve` is running that the package's serve would meet:

1. `for p in $(pgrep -f 'pledge serve'); do ps -o pid,lstart,command -p "$p"; done`. Expect nothing
   on a Mac that serves no approvals. A line is a running `pledge serve`; its `lstart` is when it
   began. One that began before the install of step 8 is the older release's: it holds this
   account's record and sockets, so the package's serve will not start beside it (launchd tries
   again every 10 seconds) and step 13's `pgrep` shows it too. **To see**: each line.
2. `launchctl print "gui/$(id -u)/de.c-it-work.procession.pledge.serve" | grep -E 'state|pid|last exit'`.
   Expect `Could not find service` where no package is installed; with one, `state = running` and a
   `pid`, or `state = waiting` with a `last exit code` where the serve cannot start.
3. `ls -la "$HOME/Library/Application Support/pledge"`. Expect `No such file or directory` where
   this account never ran pledge; else `config.json`, `record.jsonl` and `keys/` (the older release's
   key files) or `own-keys.json` (a release's pledge made keys in the key holder). **To see**: which of the two is there. `own-keys.json` there means step 10 is a
   setup again at the same site or, for another site, the refusal with `already-exists` of the
   note under step 10.
4. `grep -E '"(person|site|address)"' "$HOME/Library/Application Support/pledge/config.json"`. Expect
   `No such file or directory`, or no line, where `config.json` names no person and no broker (a first
   setup); else the person, the site and the broker's address this account serves. Compare the site
   with the site this run is for (step 9's bundle `<login>-<site>.pledge` carries its name): the same
   is a setup again, another is the refusal at step 10. `config.json` holds public values only, no secret. **Stop**
   before step 8 if it names another site than this run's: step 10 will be refused (note under
   step 10), and what then is the operator's decision for this account; tell the mayor.

**Optional, beside an older serve: the key holder's run against the installed package.** One command,
from the root of any checkout of this repository that has the installed release's commit:
`sh crates/p-ledge/mac/person/installed-approval.sh`. It reads what the run needs (the installed pledge and the
commit it was built from, every running `pledge serve`, the package's two holder services, the names in the
state directory) and stops at the first line that differs with nothing made; it then runs
`run.sh --installed` in a throwaway clone of the repository at that commit, so that this checkout is neither
switched nor touched and may be dirty; at every end, Ctrl-C included, it removes the clone, reads the serves
again and compares them with the first reading (the same serves, none more), and prints the paths of its log and
of run.sh's record. Where a holder service is not loaded it says not to log out and in while an older serve
runs. The run covers `approval` and `withdrawn` for the session. About 6 minutes of the person, 3 for
`--steps 30a` (estimates; not measured on a Mac), plus a cold build of `ask-pledge`.

**A. The release** (any time before step 8; nothing at the provider):

1. After `gastown/sync --apply` has brought `agent/main`:
   `git switch --detach agent/main && sh ci/package/release.sh`. Expect its steps 1 to 8, one
   question answered by typing the tag's name (`release-` and today's date), the log's path last.
   Person: about 2 minutes; how long it runs is not measured.
2. `sh ci/package/build-mac.sh`. Expect its step 8 with the archive's digest. Person: 0 minutes.
3. `sh ci/package/sign-mac.sh --publish`. The keychain asks: Allow, never Always Allow. Expect step 7
   the notary's Accepted and Gatekeeper's accepted, step 8 the package's digest and a line
   `"client_release": ...` with its url. Keep that line: the site's pin names it (step 7). With
   `--publish` because the site pins the published package, and a later run of this step with
   `--publish` makes another package with another digest: run it once. Person: about 3 minutes.
4. Set the package's path once for the later steps, in the same Terminal:

   ```
   TAG=$(git tag --points-at HEAD --list 'release-*')
   PKG=$HOME/procession-archives/$TAG/mac/release/procession-$TAG-arm64.pkg
   ls -l "$PKG"
   ```

   Expect one tag and the package listed. A new Terminal sets them again with the same lines, from
   this directory.

**B. Before the site's part one:**

5. Atticus's facts, from Atticus's own settings: the server, the account and the path it backs up
   to, and the key it logs in with. Then `launchctl list | grep -i atticus`: what runs of Atticus
   beside its app. Write them down for the site's part one and for step 17. Person: about 5
   minutes.

**C. The site's part one** (its page: the box's host key, the directory of the repository and the
one above it, the sub-account, the box's automatic snapshot plan, the report to the mayor):

6. Do it as the site's page says. Put the `client_release` line of step 3 into the report too.
   Person: about 20 minutes.
7. Wait until the mayor's change of the site's model has landed and `gastown/sync --apply` has
   brought it: the person's row with the sub-account, the provider's block with the path and the
   host key, and `client_release` pinned to the release of step 3 with the line step 3 printed (a
   pin of a release that does not send `backup_key` is replaced by it, not acknowledged: the check
   is `git merge-base --is-ancestor 352ee842 <the release's commit>`, which exits 0 for it).

**D. Setup and enrolment** (the site's part two, with procession's steps between):

8. Install the package (on a Mac with a second account that has its own pledge: that account
   logged out first, see above): `sudo installer -pkg "$PKG" -target /`, then `pledge --version`. Expect
   `installer: The install was successful.` and `(release <the tag of step 1>, built from ...)`.
   Do not open `/Applications/preserve.app` from here until the session (step 14): its setup makes
   the repository password and shows it once in the Mac's life, and the session then cannot show
   it. Person: 1 minute.
9. The invitation, as the site's page says, with the bundle written into the Downloads folder
   (`fundament person invite` with `--out "$HOME/Downloads"`). Expect `<login>-<site>.pledge` in
   Downloads, the line that the bundle names the backup target, the date it is good until, and the
   one-time code as the last line. Write the code on paper and keep it until step 14 has ended: the
   session's own setup asks for it again (where that is owed). Run step 14 before the date the
   invitation is good until. Person: 2 minutes.
10. `pledge setup "$(ls -t "$HOME"/Downloads/*.pledge | head -n 1)"`. Type the code, look at the
    window (it names preserve's backup key), Go on to the touch, touch. Expect
    `pledge is set up for <login> at the site <site>.`, either after making the four keys (a first
    setup) or after `name the four existing keys ... again` (a setup again), and
    `Send this file to the administrator:` with the `.enrolment` path beside the bundle. A refusal
    (`already-exists`, `a first setup takes no VPN key`): stop, nothing is sent; tell the mayor what
    it said. Then `pledge keys list`: a line that begins `bound`. Person: about 5 minutes.

    Where this Mac's pledge state was written by `release-2026-12-01` (approval keys as files in
    `keys/` under `~/Library/Application Support/pledge`), the package's pledge keeps its keys in
    the key holder and never reads, moves or removes those files, and reads `config.json` as it
    stands (`crates/p-ledge/src/package_form.rs`, `serve.rs` `choose`). What the setup then does
    depends on that `config.json` (`crates/p-ledge/src/setup.rs`, `check` and `differs`):

    - It names no person and no broker, or no `config.json` is there: a first setup, the first
      wording above, nothing to move aside. It makes four new keys (P-256), writes the bundle's
      person and broker into `config.json` beside the members that are there, and leaves the old
      files unread where they lie. A `vpn/key.pk8` that is there is refused (`already-exists`); 12-01 made none.
    - It names the bundle's own person, site, broker and anchors: `config.json` is no refusal, and
      what tells a first setup from a setup again is `own-keys.json` in the state directory (the
      keys pledge made, `crates/p-ledge/src/setup.rs` `check`). Where it lists the four keys (one
      per purpose) and the key holder has them, it is a setup again: the window says `name the
      four existing keys of <login> to the site <site> again: ...` and no key but the VPN key and
      the backup key is made. Where it is not there, as in a state of `release-2026-12-01` (keys
      as files, no `own-keys.json`), or lists none of the four, it is a first setup, however well
      `config.json` fits the bundle: the window says `set up pledge for <login> at the site
      <site>: make the keys ...`, four new keys and the bound key are made, `config.json` keeps its
      other members, and a `vpn/key.pk8` that is there is refused as above. A part of the four
      (not one of each purpose) is refused with `already-exists`, nothing made. Look before the
      setup: `ls "$HOME/Library/Application Support/pledge/own-keys.json"` finds the file or says
      `No such file or directory`.
    - It names another person, another site, another broker address or name, or other anchors
      (`config.json`'s `person` and `broker`, which check 4 above shows): the
      setup is REFUSED before anything is made, with `config.json is of another site` (or
      `config.json is another person's`, `config.json names another broker`, `an anchor in
      config.json ... is another one than the bundle's`) and `Nothing was made, nothing was
      overwritten.` A Mac where approvals at another site are in use is this case. Nothing is sent,
      nothing is changed: stop, tell the mayor the line it said, and do not go on with steps 11 to
      13. Setup never replaces or merges a site and never deletes a key.

    What moving `config.json` aside, the way the refusal's words say, loses and keeps. Only where the
    operator has decided that this account's pledge is to serve the new site from now on; it ends the
    other site's approvals in this account:

    ```
    launchctl bootout "gui/$(id -u)/de.c-it-work.procession.pledge.serve"
    mv "$HOME/Library/Application Support/pledge/config.json" "$HOME/Library/Application Support/pledge/config.json.other-site"
    launchctl bootstrap "gui/$(id -u)" /Library/LaunchAgents/de.c-it-work.procession.pledge.serve.plist
    ```

    Expect no output from the three. A `pledge serve` of the older release that still runs (check 1
    above) holds the record's lock and the sockets, and the package's serve does not start until it has
    ended: end it where it runs (Control-C in its terminal window). Then the setup of step 10 is a
    first setup (no `own-keys.json` is there). Lost: the old file's `person`, `broker` and
    `hosts`, `services`, `tls_root`, `deadline_seconds`, `max_waiting`, `service_group` leave the
    active state, and the setup writes a new `config.json` with the bundle's person and broker only;
    moving the old file back (with `pledge serve` stopped) brings them back. Kept: the old file under
    its new name, the 12-01 key files, the record, anything at the other site. Not undone by moving
    the file back: at the new site step 11's enrolment replaces the row's approval keys, and the other
    site's approvals work with this release's pledge again only through a setup from that site's bundle
    and an enrolment by its administrator, which in turn is refused while `config.json` names the new
    site. Where this account's pledge was already set up with a release's package for the other site
    (an `own-keys.json` is there), moving the file is not enough: its four keys are there and the
    setup says `there are keys already, and this pledge is not one that is set up` (`already-exists`);
    the way out is to retire them (`pledge keys retire`), which deletes the other site's keys. One
    account serves one site's approvals with the release's package (see "One account, one site" in
    `doc/a-persons-approval-keys.md`). Where this Mac's person has a second site, this note is not
    the way: the first site moves to an account of its own by `site-account.sh` (its `retire-old`
    does the three lines above on the whole state directory, in the right order, with its checks).
11. The enrolment, as the site's page says, with the file of step 10 and `--in-person`, comparing
    the fifth fingerprint with the `bound` line of step 10; then what `enrol` says last (commit the
    person file, the converge it names) and, where it wrote a `.vpn` file, that file to pledge.
    Expect `mac_backup.key` in the row. Where step 10 made four new keys, the row's four approval
    keys are replaced by them: approvals stop until the site's broker has run the converge `enrol`
    names, so run it now. Person: about 5 minutes.
12. The bound key's line into the sub-account, as the site's page says (over SFTP as the box's main
    account, the line as the only line of the sub-account's `.ssh/authorized_keys`). Atticus keeps
    its own login unchanged. Person: about 5 minutes.
13. Take the package away (every other account of the Mac logged out first: Apple menu, Log Out
    in that account; the uninstall ends the agents of the account in front only):
    `sudo sh /usr/local/libexec/pledge/uninstall.sh`. Expect
    `pledge package: removed.` Then:

    ```
    ls -l "$HOME/Library/Application Support/pledge/backup/site.json"
    ls "$HOME/Library/Application Support/p-reserve/repository-password"
    pgrep -fl 'pledge serve'
    ```

    Expect the first listed, the second `No such file or directory`, the third nothing. Not before
    step 11's comparison: it needs `pledge keys list`. Person: 1 minute.

**E. The session:**

14. `sh ci/hand-test/session.sh --list --rc 2`, then `sh ci/hand-test/session.sh --rc 2`. It
    needs: the checkout clean on the tag of step 1, no package installed, no `pledge serve`
    running (in any account: it names the account of each one it finds, and an account other than
    yours is logged out), the bundle in Downloads (where there are several it asks for the number: take the
    newest, of step 9), the code of step 9 at hand, `restic`, `rustfmt` and `clippy` for the
    sweep. Expect the list with the minutes of a person, one `Go on?`, then the parts. The first
    backup's part shows preserve's repository password once: into the password manager. It writes only to
    the test path beside the site's path (the same name with `-hand-test`) and reads the site's
    path once, which answers `wrong-password`. Where preserve's daemon runs with the package
    installed it may try the site's path and fail with `wrong-password`, writing nothing, and
    post "Backup needs your attention": expected until the switch. Expect last the two lines of
    the switch, then the record's path. Without the switch's lines stop here: the record says what
    differed. Person: as the list says.

**F. The switch** (in one sitting, right after the session or later; the package stays):

15. `sudo installer -pkg "$PKG" -target /`, with every other account of the Mac logged out (the
    install ends the agents of the account in front only; the other account logs in again after).
    Expect `installer: The install was successful.` Person: 1 minute.
16. Full Disk Access for preserve: the session's removal of the package took it away. System
    Settings, Privacy and Security, Full Disk Access, add `/usr/local/bin/preserve` and switch it
    on. The switch reads it from preserve's daemon (`file_access`) and stops before it changes
    anything, naming the grant, unless it says `granted`: without it the first run after the key is
    deleted would back up nothing, and the gap would grow. Person: 2 minutes. Whether Full Disk
    Access is given once for the Mac or once in each account, and whether the uninstall's reset
    (`tccutil reset`) takes it from every account, is **not verified** until a Mac has shown it: on
    a Mac with a second account, look at System Settings, Privacy and Security, Full Disk Access, in
    each account that runs preserve, and write down what you see.
17. Open Atticus's settings and the provider's Console in a browser, then
    `sh crates/p-reserve/mac/hand-test/switch-run.sh`. Its step 2 asks whether Atticus backs up to
    the same directory; it names the repository as the sub-account sees it, and Atticus may log in
    as the box's main account, which sees that directory under the sub-account's directory: where
    it is that directory, answer `y`. Switch
    Atticus's scheduled backups and its prune off, leaving Atticus running. When it asks for the
    provider's snapshot: in the Console, the box's snapshots, take one now and see it listed (menu
    names not verified). Then the word `switch`, Atticus's password at preserve's own prompt (never
    at the script's), Touch ID or the password for the device owner's yes, the dry run's list to
    judge, the first run (minutes to hours where no parent is found), and in Atticus a backup that
    must be refused. Expect the record `~/procession-archives/hand-checks/switch-<time>.log`.
    After a stop the same command goes on. Person: about 15 minutes.
18. Send back the session's record (step 14's last line) and the switch's record.
19. The day after, where the session left `pruned` owed:
    `sh crates/p-reserve/mac/hand-test/first-backup-run.sh --only pruned`. Where the sub-account
    does not see the box's snapshots it prints a block for the box's main account. Person: about 5
    minutes.

## The flow tests in the sweep

A hand script's flow test, in the directory `tests` beside it, runs against
stand-ins and needs nobody. A time limit in one is `time_limit` of
`ci/hand-test/tests/time-limit.sh`: stock macOS has no `timeout`.
`ci/sweep/sweep.sh` runs them, one step
`flow-<owner>-<name>` each, `<owner>` being `ci` or the crate:

- the full sweep: every one, in `ci/hand-test/tests/` and
  `crates/*/mac/hand-test/tests/`;
- `--since <commit>`: where a file in a hand-test directory other than a `.md`
  changed, the tests of that directory that reach the file (`ci/sweep/flows.py`:
  a test that names the file, or a script that names it, and so on, by whole
  file names; every test of the directory where none does); `flow-ci-session`,
  which also checks the options and record lines of the real scripts, where a
  hand script in any of those directories changed. A change to `window-run.sh`
  runs `window-run-test.sh` (4 s) and not `setup-run-test.sh` and `run-test.sh`
  (about 20 s each); a change to `found.sh`, which the scripts source, runs
  eight of them. The selection reads file names only: a file that a script reads
  by a name it builds at run time is not seen, and the full sweep runs every
  test.

A change of a page that a test reads (`crates/p-ledge/doc/`) runs none of them
with `--since`.

A flow test gives the same result however the sweep was started. A shell starts a
background job with INT and QUIT ignored (and HUP too under `nohup`), and every
program under it keeps that: a script under test that traps INT never gets the
signal, one that does not trap it is not ended by it, and a shell script cannot
set a signal that was ignored at its own start back to its default. Every flow
test therefore begins with `signals_default "$@"` of
`ci/hand-test/tests/time-limit.sh`, before it makes anything: where a signal is
ignored it starts the test again, through `perl` (on a Mac as on Linux, as
`time_limit` does), with INT, QUIT, HUP, TERM and PIPE at their default. The sweep
starts each flow test with those five ignored, so that a test without the call
is red where it signals what it starts
(`a_flow_test_gives_the_same_result_with_signals_ignored_at_its_start`, held by
`ci/sweep/tests/flow-signals-test.sh`, step `sweep-tests`).

The selected tests run side by side, three at a time, the three longest first. Since 2026-12-17 the whole set takes
123 s at a load of about 15 on the Linux guest (24 CPUs, shared by every build there), 254 to 258 s before at a load of
28 to 32. Each test's own time is in the sweep's output (`flow-<name> took N s`); with the load on 2026-12-17, in
seconds: `app-run` 54, `package-run` 52, `pty-check` 45, `bound-run` 45, `first-backup-run` 37, `helper-run` 26, `run`
26, `setup-run` 18, `control-run` 13, `session` 12, `identity-run` 6, `window-run` 4, `sftp-run` 2,
`preserve-look-run` 1. Nothing was measured on a Mac.

Two causes made `run`, `setup-run` and `package-run` take 137, 142 and 176 s, and both are gone. The hand scripts pause so
that a person sees what they did (`sleep 10`, and `sleep 1` between two looks; 127 s of them in `run` and in
`setup-run` each), and nothing a stand-in answers depends on the length of such a pause: the two tests put a `sleep` on
the PATH of the script that takes a tenth of the time (`quick_pauses` of `ci/hand-test/tests/time-limit.sh`). The
script's waits for an event count their pauses, so their ceilings shrink with them (the hang guard of 120 s is 12 s
there). `package-run`'s stand-in for `open` waited the whole hang guard for an app that pledge had dropped, which does
not act: the case that drops it says so (`app-dropped`) and the stand-in does not wait for it.

No test is kept in a serial group. A flow test runs beside others, of this run
and of other checkouts: it matches processes and files by its own directory
only, or by a stand-in of its own for `pgrep`, never by a name that another test
or session could carry.

### A setting before a function call

In the `sh` of a Mac (bash 3.2 as `sh`, POSIX mode) a setting before a call of a
shell function (`STUB_OPEN=1 go ...`) stays set after the call, so a switch
written for one case of a test reaches every case after it. dash, bash 5 and
mksh, which the guest has, drop it at the end of the call, so the guest never
showed it (rc6, 2026-12-13: four flow tests red on a Mac, green in the guest).
A setting before a program (`PATH=... sh run.sh`) is no such case, and neither
is one inside `$( )` or `( )`, which end with it. The step `shell-settings` of
the sweep (`ci/sweep/shell-settings.py`) refuses every script, the tests and the
hand scripts too, that writes the first kind; its head says what it cannot see.
Write `with NAME=value fn args` (`with() { ( export "$1"; shift; "$@" ); }`, a
subshell), or hand the value to the function as an argument.

The guest can show the fault itself: Debian's `ksh93u+m` and `zsh` run as `sh`
keep such a setting as the Mac's shell does. The flow test `control-run-test.sh` of the
rc6 candidate (`26eaa6b`) is green under dash and red under ksh93 with the
failures the Mac showed. Taken from the signed archive into a scratch directory,
never installed:

    d=$(mktemp -d) && (cd "$d" && apt-get download ksh93u+m \
      && dpkg-deb -x ksh93u+m_*.deb root) && ls "$d/root/usr/bin/ksh93"
    # then, from the checkout, with TMPDIR a short directory of your own:
    "$d/root/usr/bin/ksh93" crates/p-ledge/mac/hand-test/tests/control-run-test.sh

What ksh93 does differently besides is not the Mac's: the exit status of a
process that a signal ended is 256 plus the signal's number, so a test that waits
for a child and compares `$?` with 143 fails under it whatever the script does.

## How a script asks the person

A hand run costs a person's time and attention. A script checks itself whatever
needs no person and asks only what does. A new script follows these rules.

**No value to fill in.** The command a page gives has no angle bracket and no
capital-letter stand-in. What a script can find it finds: the commit is the
checkout's own, shown, and the run stops where tracked files differ; the signing
identity is the keychain's one identity of the kind needed, asked about only
where there are several, and the team is read from it, never written into the
repository. An option for such a value is for a test's stand-ins and for a
script that calls this one.

**A window or a prompt to look at:**

1. **Before it comes**, name what to look at, numbered, at most four things, in
   the words the window or prompt uses (the title as it reads, the labels in
   their order, the buttons), and say how it will end.
2. **Hold it up while asking.** Where the script starts the window and the window
   waits for a press, start it in the background, ask while it is up and only
   then say what to press. Give it 10 minutes; a window that ends before the
   questions are answered is a difference. Where the script cannot hold it (a
   system prompt that ends with the touch, a keychain prompt, one that comes and
   goes by itself), keep rule 1 and ask afterwards.
3. **One thing at a time.** Each question names one item and is answered `y` or
   with what was seen instead.
4. **Drop what was typed ahead** before each question, so that it is not read as
   the answer.
5. **That a window leaves the keyboard alone** is checked by the answer itself:
   the first question asks for `y` without a click anywhere, and the script
   checks that the window was still up when the line arrived.
6. **No screenshot.**

`crates/p-ledge/mac/hand-test/window-run.sh` is the example.

## The trial of the runner account

`ci/runner/account-trial.sh` is the one script for the trial of the Mac's test steps in
a macOS account of its own, `procession-ci` (the design of a release by promotion
puts the Mac half of a dry run on a runner there; nothing of that design is built
before this trial's result). It is run in Terminal of the operator's own account, from
the root of a checkout of procession, one subcommand at a time, in this order:

```
sh ci/runner/account-trial.sh account
sh ci/runner/account-trial.sh probe
sh ci/runner/account-trial.sh trial
sh ci/runner/account-trial.sh cleanup
```

`jobprobe` (below) comes after `account` at any time; it belongs to the runner's start as a launchd job, not to
the trial.

There are two forms of entering the account, and the trial's first question is which of
them keeps the account's processes out of the operator's GUI session. Form (i),
`sudo -u procession-ci`, changes the uid and nothing else: the processes keep the
bootstrap namespace and the audit session of the person's login, and `launchctl managername`
says `Aqua`. Form (ii), `sudo launchctl asuser UID sudo -u procession-ci`, starts them in the
account's own domain, where `managername` says `Background`.

What a Mac showed (macOS 27.3, 2026-12-22): in form (i) `managername` is `Aqua`, the audit
session of the account's process is the person's own (flags `has_graphic_access`, `has_tty`,
`has_console_access`, `has_authenticated`) and the account reads the person's pasteboard. In
form (ii) `managername` is `Background`, the audit session is one of its own (flags empty), the
pasteboard is not reachable, and the responsible process is still the person's terminal program.
Form (ii) also brings up the account's launchd domain `user/UID`, and with it macOS's per-user
agents running as the account (`distnoted`, `mdbulkimport`, `cfprefsd`, `pkd`, `lsd`, `trustd`,
`secd`, `containermanagerd`). They are the system's: `pkill` ends them and launchd starts them
again, and `sudo launchctl bootout user/UID` exited 0 while a `sudo launchctl print user/UID`
right after it still succeeded. What brings the domain back is not known; `account` and
`cleanup` record readings that show it.

The scripts treat those agents as follows. A process of the account is an agent of its launchd
domain where its parent is pid 1, its executable's name is on the short list in
`ci/runner/account-trial-read.sh` (the eight above), and, where `ps` gives an absolute path,
the path lies under `/usr/sbin/`, `/usr/libexec/` or `/System/`. Such processes are listed in the
record under one heading, do not stop `trial`, are no difference in `cleanup` and are never ended
in a loop. Every other process of the account stops `trial` and is ended by `cleanup`. A process
named like an agent that fails the parent or path test is said not to be one and is treated as any
other. It is a list and not a rule because the account can load a job of its own into its domain
under any label, with parent 1 as well; the list grows by what a Mac shows.
`account` enters the account once in each form and records four lines for each:
`launchctl managername`; the audit session of a process of the account, from
`sudo launchctl procinfo`, against that of the operator's shell; the responsible path
`procinfo` names; and whether `pbpaste` as the account gives the digest of the operator's own
pasteboard (only that comparison is recorded, never the contents or a digest). Where a number
cannot be extracted from `procinfo`, the lines of its output that name audit, session, asid or
responsible are printed in its place (those lines only, also for the operator's own shell), and
the whole `procinfo` output of the account's process is in the record. These are readings, not checks, and they decide how the runner is
started; only one line is compared: form (ii) with `Aqua` or `LoginWindow` is a `DIFFERS`.
Put some text in the pasteboard before `account`, or the pasteboard line says `not shown`.

- `account` (about 3 minutes): makes the account where there is none, asks for sudo and
  then for the new account's password (sysadminctl asks it on the terminal; it is the
  person's to choose and is not needed again), and checks one line each: not in `admin`,
  UniqueID 501 or above, home mode `drwx------`, and what `sudo -u` into it gives;
  then the readings of the two forms above (about 40 seconds), and after form (ii) the
  readings of its launchd domain: a look at the account's processes, one
  `sudo launchctl bootout user/UID`, four looks over nine seconds, one
  `sudo launchctl print user/UID`, one more look. They are findings, never differences, and
  answer whether `bootout` empties the domain and what brings it back. On an account that is
  there it only checks and reads.
- `probe` (about 5 minutes, reads only): what other accounts read of the person's files
  outside the home (a file is listed only where another account can reach it along its
  whole path: each is opened, read only, as the account where it is there; the record
  says how many entries were left out), each volume's `Owners` line, and GitHub through
  the person's `gh`: collaborators, deploy keys, the counts of Actions secrets and of
  environments, the approval for workflows of fork pull requests. Three answers are the
  person's (the readable files, the installed GitHub Apps, and the fork approval where the
  API does not answer); each takes `y` or `n` only, is asked again twice for anything
  else, and is then recorded as not answered. The exit code says whether all were as
  expected.
- `jobprobe` (under 2 minutes, one `y` or `n` question; after `account`): reads on the Mac what the
  runner's start as a launchd job in the account's own domain `user/UID` rests on. They are
  readings, not comparisons: one throwaway job `procession.probe` is bootstrapped by root from a
  plist in a root-owned directory under `/var/run` (keys `SessionCreate`, `ProcessType Background`,
  `LaunchOnlyOnce`, `RunAtLoad`, no `UserName`, output files in a directory of the account), the
  script reads it and ends it in `cleanup`'s order. The raw output of every `launchctl`,
  `codesign`, `procinfo` and `sfltool` call is in the record whole, under a heading naming the
  command; one line each says what the readings below read, or that it could not be extracted.
  R1: which form of the bootstrap loads (a root-owned 0600 plist; mode 0644;
  `LimitLoadToSessionType Background`; last `launchctl asuser UID launchctl bootstrap`), tried in
  that order, stopping at the first that loads, each that did not recorded with its exit code and
  output. R3: whether `launchctl print user/UID` lists each process of the account as a service
  and where its definition lies. R4: what `codesign --verify -R='anchor apple'` says to root for
  each process of the account (one of them an ad hoc signed copy of `sleep`, which is no Apple
  program). R5: the responsible pid and the audit session of the job and of its two sleeps,
  against the job's own pid and this shell's. R6: whether `ls` of the TCC directory differs between
  this shell, form (ii) and the job. R7: the question whether a "Background Items Added"
  notification appeared, and what `sfltool dumpbtm` names of procession after the end. R10: who
  owns the job's output file. Only three things are a `DIFFERS`: R5 (a responsible pid of the job
  or of a child is not the job's own pid, or the job's audit session is this shell's), anything
  of the probe left after its end, and the question not answered. The end is the same on every
  path (a stop, Ctrl-C, a signal): the service booted out, the account's processes ended, the
  directory under `/var/run` and the account's directory `jobprobe` removed, sudo's credentials
  dropped. What it asks: sudo's password once, and the one question. Nothing of this was
  measured on a Mac when it was written; the sample text of the tests is modelled.
- `trial` (about 5 minutes of a person at the start, then hours with nobody): clones
  GitHub's `agent/main` anonymously in the account (the commit of the person's
  `agent/main`; `gastown/sync` comes first), installs the pinned Rust with rustup there,
  records what the account has (Xcode, jq, restic, crontab, the person's home), and runs
  `cargo fetch --locked` and every step of `sh ci/sweep/sweep.sh --test-steps` (in form (ii)
  where a reading at its start gives `Background`, else in form (i); the line `FORM` at its
  start and the `RESULT` say which and why; `--form sudo` or `--form asuser` forces one), each as
  `release.sh` step 3 runs it, under `time -l` and `taskpolicy -b`. The agents of the account's
  launchd domain are listed and do not stop it. One line for each
  step: exit code, seconds, peak resident bytes, and where the same step stands in the
  newest `~/procession-archives/before-tag/*-tests`. A red step does not stop it. Ctrl-C
  ends the account's processes, takes away the crontab line it made and writes what was
  measured.
- `cleanup` (1 minute): boots out the account's launchd domain `user/UID` first, looks four
  times over nine seconds (with `ps`, no `launchctl` call in between), ends the account's
  processes that are no agents of that domain, reads the domain once with
  `sudo launchctl print user/UID` and looks once more (readings, no difference), then takes
  away the trial directory, `.cargo` and `.rustup`; `--remove-account` (asked once more, by
  name) deletes the account and its home.

Two facts hold for every subcommand that starts anything in the account. The account's
processes have no terminal: each command runs in a session of its own (a small `perl`,
started by `sudo` as the account, forks, calls `setsid` and execs), so it cannot open
`/dev/tty`, read what is typed in the operator's window, write to its screen or push keys
into it. `trial` checks this in the account before any step runs and stops where
`/dev/tty` opens (the line `no terminal: ok`); the readings of both forms are taken in that
same terminal-less session. And every subcommand that asked for `sudo` ends, on a good
end, a stop or Ctrl-C alike, with `sudo -k`: the keep-alive stops and the credentials of
that terminal are dropped, so a `sudo` typed there afterwards asks for the password. While
`trial` runs, that terminal window is used for nothing else.

`home` stands apart from that order: `sh ci/runner/account-trial.sh home` makes the
person's own home `0700` after printing its modes and ACL, and `home --undo` puts back
the mode it found (written to `~/procession-archives/hand-checks/runner-home.state`).

Text the account wrote (the clone, rustup, a step, what the probe job printed) reaches the operator's terminal
only with control characters removed (`LC_ALL=C tr -cd '\11\12\40-\176'`).

Each subcommand writes one record, `~/procession-archives/hand-checks/runner-<subcommand>-<time>.log`,
ends with one `RESULT` line, and prints the record's path before it; send that file
back. Exit code: 0 as expected (the trial: it ran through), 1 a difference or a stop,
2 it could not start. The records hold no secret. No runner is registered here.

## The checks

- `pty-check.sh`: the tests of `p-ermit` and `p-ledge` that need a pseudo-terminal,
  built and run in a person's session with the session's own `TMPDIR`. They must
  end by themselves and leave nothing behind. What a run left it tells by a mark
  of its own in the names of the test directories (`PL_TEST_RUN`); it lists and
  removes no directory of another run.
- `ci/hand-test/tests/account-trial-parse-test.sh`: what `ci/runner/account-trial.sh` reads
  from text (which processes of the account are agents of its launchd domain, the audit
  session, uid, flags and responsible pid of `procinfo`, the lines of `launchctl print`), against
  sample text of what a Mac printed (the sample for `launchctl print` is modelled), and the flow of
  `jobprobe` (the order of the calls, the plist's keys, the forms of R1, the end on every path)
  against stand-ins for `sudo`, `launchctl`, `codesign`, `sfltool` and `ps`; it runs on any
  system and shows nothing of macOS or `launchctl`. The landing check
  runs it where `account-trial.sh` or `account-trial-read.sh` changed.
- `ci/hand-test/tests/pty-check-test.sh`: the tests of the script's own flow, against a
  stand-in for `cargo`; they run on any system. They show nothing of `cargo`, a
  pty or macOS.

```
sh ci/hand-test/pty-check.sh
sh ci/hand-test/pty-check.sh --undo
sh ci/hand-test/tests/pty-check-test.sh
```

Run `pty-check.sh` in a terminal of the logged-in session (not over ssh), from the
root of the checkout to check, with no other test run of `p-ledge` at the same
time. The run is for the commit the checkout is on: the script prints it and stops
where tracked files differ from it. Its options (`--commit`, `--heavy`,
`--stall`) are for its test and for a script that calls it. It exits 0 when every
step is as expected, 1 when a step differed, the run was stopped or something is
left, 2 when it could not start. It prints the path of its record last; send that
file back. A run that stops leaves nothing but `target/` and the record; if it
says something is left, `--undo` takes away what it listed.
