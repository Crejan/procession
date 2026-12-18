---
id: a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it
title: A Mac's hand session writes only to a test repository beside the site's path, and the switch of an adopted repository follows the session as its own step
date: 2026-12-18
status: accepted
---

# A Mac's hand session writes only to a test repository beside the site's path, and the switch of an adopted repository follows the session as its own step

Accepted by the mayor on 2026-12-18 as the working out of the operator's direction of that day.

Sources are `path:line` on procession `agent/main` at `7bbaae2`, and on
fundament `agent/main` for the accepted record
`doc/adr/a-persons-mac-backup-at-an-sftp-box-has-an-account-the-provider-named-in-the-persons-row.md`
(named "the box record" below) and the pages it points to. A path of
fundament or c-it-work is named with the project first. Nothing was built or
run, and nothing here was seen on a Mac or at a storage box. Where the takeover
record
([`on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key`](../../crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md),
proposed) is still open between its options A and B, each point says what
holds for both and what differs.

## Context

The operator's direction of 2026-12-18: the session at the next candidate
shows, at the operator's own site, a real preserve backup of the operator's Mac
to the site's storage box over SFTP, and the move from Atticus to preserve in
the existing repository, without a gap.

What the hand script of preserve's first backup does today
(`crates/p-reserve/mac/hand-test/first-backup-run.sh`):

- It runs against the person's own pledge and preserve and the site's target
  as pledge keeps it (`:7-8`). Its configuration backs up a test directory
  `~/preserve-hand-test-source` to the target `site` (`:137`, `:467-469`).
- It backs up into the repository at the bundle's `backup.path`: `reprovision`
  (`:954`), the first backup (`:966`) and later runs (`:884`, `:1235`,
  `:1249`, `:1378`). It leaves that repository with the test's snapshots on
  purpose (`:20-22`).
- `pruned` prunes it with `keep_last = 1` (`:1186-1188`), guarded only by a
  count of snapshots whose path is not the test's (`:1180-1185`); `pruned`
  looks for the provider's snapshots under `.zfs/snapshot` of the account and,
  where it sees none, says it waits for the next one (`:1165`, `:1169-1175`).
- `account` asks the person whether the account's quota is the one the site
  states (`:1156-1157`).
- It changes pledge's copy of the target (`backup/site.json`) for two checks
  and puts it back after each (`:365-374`, `:1192-1195`, `:1241-1243`), and at
  its end restores the target before preserve's configuration (`:197-199`).
- On a Mac, preserve's daemon prunes after a scheduled backup
  (`crates/p-reserve/SPEC.md:555`).

On a Mac whose `backup.path` holds the person's real history (Atticus's
repository before the switch, preserve's after it) each of the writing steps
above writes into that history, and a target put back mid-run points every
later step of the run at it. Before the switch preserve's password opens
nothing there and the run stops at `reprovision` (`wrong-password`); after it
the run would write test snapshots into the person's repository, and only the
count at `:1185` stands between `keep_last = 1` and that history.

What the session does with the package (`ci/hand-test/session.sh`): with
`--rc 2` the person has set pledge up and then taken the package away before
the session (`:39-43`); the session refuses to start where pledge is installed
(`:571-576`), installs the candidate's package, runs `first-backup-run.sh`
and its undo (`:1031-1036`), removes the package at its end (`:1051-1056`),
and then runs parts that build the checkout's pledge with "no installed pledge
... about" (`:1058`).

What the bundle tells a Mac: host, port, user, path, host key, the two
freshness limits (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:79-90`)
and an optional retention (`crates/p-ledge/src/backup.rs:35-52`). It names no
kind of provider and no quota. The box record keeps that object as it is
(fundament, box record `:148-153`): a box has no quota per account (`:92-101`),
and whether a sub-account sees the box's snapshot directory is not stated
(`:115-119`).

## Decision

### 1. The script never writes at the site's path

*New*; works out the direction and its acceptance that no step writes to,
prunes or deletes in a repository holding a person's real history except the
switch.

**The test path.** Every writing step of `first-backup-run.sh` runs against
the **test path**: `backup.path` with `-hand-test` added to its last segment
(`restic` gives `restic-hand-test`, `mac/restic` gives `mac/restic-hand-test`),
in the same account, with the same host, port, host key, bound key and
repository password. It is a valid `backup.path` (relative, no `.` or `..`).
The script computes it and refuses to start where it equals `backup.path`.

**How the run is pointed at it**, for the whole run and not per check:

1. At the start, before anything is changed: where preserve's daemon has a job
   running (its `status`), STOP: "a backup or prune of yours is running: wait
   until it has ended". Nothing changed.
2. preserve's launch agent is stopped (`launchctl bootout`), so that no
   scheduled backup or prune starts while target and configuration change.
3. `save site` keeps the person's `site.json`; the script writes the **test
   target**: the same file with `backup.path` set to the test path, and keeps
   it as a second copy, `site-test`.
4. Then the test configuration (`configure base_config`), then the daemon
   where a property needs it.
5. Inside the run, every "put back" of the target (`:1195`, `:1243`) returns
   to `site-test`, never to the person's file. Only `put_back` and `--undo`
   restore the person's `site.json`.
6. `put_back`, in this order: stop preserve's agent; restore the
   configuration, the ledger, the excludes and `choices.json`; then the
   target; then start the agent (`:197-205` today restores the target first,
   while the agent may run with the test's configuration).

**How the script tells a test repository from a real one**, before the first
write at the test path, read-only (`preserve snapshots site --format json`
with the test target):

| What it finds at the test path | What the script does |
|---|---|
| `no-repository` | goes on; `reprovision` makes the test repository |
| opens, and every snapshot has the one path `~/preserve-hand-test-source` | goes on: it is this test's repository |
| opens, and a snapshot has another path | STOP, nothing written: "the test path holds backups that are not this test's" |
| `wrong-password`, `failed`, `locked` or anything else | STOP, nothing written: "cannot tell whether the test path is a test repository" |

The count before `pruned`'s prune (`:1180-1185`) stays as a second guard.

**What runs where:**

| Step | Where |
|---|---|
| `reprovision`, every `preserve run`, the daemon's scheduled backups and prunes, `pruned`'s prune with `keep_last = 1`, the app's backups, `appsettings`' retention changes | the test path |
| restores, `ls`, `check`, `verify`, the app's previews and restores (the `asks`, `first`, `app` properties) | the test path |
| `mac_backup_logs_in_only_to_the_pinned_host` (another host key) and `pruned`'s path into the provider's snapshot | the test target with that one member changed, then back to `site-test` |
| `account`'s listing (names only, through the probe signed as preserve) | lists the test path **and** `backup.path`: read-only |
| one look at the site's path: `preserve snapshots site` with the person's own target, before the test target is written | read-only. Its result goes into the record: `wrong-password` (a repository preserve does not open yet: the switch is owed, section 3), `ok` with the number of snapshots, or `no-repository` |
| anything at `backup.path` that writes | nothing; no step of the script |

`rustic_core` 0.14.0 writes no lock file into a repository (its sources have
no `locks` path), so the read-only steps add nothing there. Not verified
against the box.

**Can a sub-account's directory hold the second repository?** By the
provider's documentation the sub-account has its own directory and full
access within it (box record `:32-36`), and the site's path stands in it
(`:71`), so a sibling directory can be made by the same login. Not shown: the
first `reprovision` at the test path shows it. Where it fails, the writing
properties are NOT SHOWN with the reason, and the script never falls back to
`backup.path`. The bundle's path stays fixed: only pledge's copy changes, for
the run, as it does today for two checks.

**What it leaves:** the test repository at the test path (today's repository,
`:20-22`, moved beside), counted in the box's space, which has no quota per
account. The sub-account's directory then holds the person's repository and
the person's test repository; the takeover record's "holds only the Mac's
repository" (its point 2) protects that the bound key reaches no other
repository, and that still holds.

**A gap during the run:** while the run lasts, the person's own sources are not
backed up by preserve (the configuration is the test's). Before the switch
Atticus is still the writer, so the session at the next candidate leaves no
gap; on a later candidate the backup after the run catches up by the
schedule's `max_age`.

DECIDED (mayor, 2026-12-18, D1): accepted as written. Every writing step of
`first-backup-run.sh` goes to the test path; the site's path is only read; the
stops, the changed order of `put_back`, the test repository left beside the real
one stand; there is no fall-back to the site's path.

### 2. The properties at a storage box

*Works out* the box record.

| Check of the first-backup part | At a `zfs-host` | At a `sftp-box` |
|---|---|---|
| `mac_backup_key_is_the_enrolled_bound_key`, the first backup, the restore (`first`) | holds, at the test path | holds, at the test path |
| `mac_account_is_confined_to_its_path` | holds: the listing shows nothing outside the account | holds in the box's sense: the sub-account reaches its own directory only (box record `:32-34`); the listing shows the test path, `backup.path` and nothing of another person or of the site's own repository. The question to the person names that the directory holds both of the person's repositories |
| `mac_account_quota_holds` | the site's probe shows it (`offsite_account_*`, fundament `doc/model/storage.md:346-348`, `doc/operate/add-person.md:250-252`) | nothing to hold: a box has no quota per account (box record `:92-101`) |
| `provider_snapshot_holds_what_a_mac_pruned` | as today | by what the account sees (below) |
| `mac_backup_logs_in_only_to_the_pinned_host`, `bound_key_serves_only_preserve` | as today | as today; whether port 23 takes the bound key's type is first shown by `first` (box record `:133-135`) |

**The kind is not in the bundle**, and the script needs none if the two rows
that differ are decided this way (recommended, option K2 below):

- `mac_account_quota_holds` leaves the Mac's session at both kinds: at a
  `zfs-host` the site's probe shows each person's account with its quota
  within the hour, which is the property and needs no person at a Mac; at a
  box there is nothing to hold. `account` keeps its confinement look and
  drops the quota question (`:1156-1157`). The hand check's row in
  `doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:267-268` then
  names the probe as its evidence: a change of that accepted record, the
  mayor's to accept.
- `pruned` decides by what the account's listing of `.zfs/snapshot` returns,
  not by a kind:

| The account's listing of `.zfs/snapshot` | What the script does |
|---|---|
| names snapshots | as today, with the test path: prune the test repository, read the noted backup back from the provider's snapshot, equal by SHA-256 |
| the listing succeeds and names none | waits, as today (`:1175`) |
| the directory is not there or refused | the account does not see the provider's snapshots. The Mac still forgets and prunes the noted backup in the test repository and checks it is gone (as `:1186-1191`); the read-back is replaced by the **main account's look** |

**The main account's look**, where the sub-account sees no snapshots. A Mac
holds no key of the main account (box record `:111-113`), so the look runs
where the site's own repository is written: c-it-work's host `data` writes
`restic/data` in the main account `u655117` (c-it-work `home/backups.yml:7-12`,
`home/site.yml:32-33`). The script prints one block, with every value filled
in by itself (the box's host and port from the target, the test path, the id
of the noted backup, a glob over the sub-account's directory, since the Mac
does not know its name):

    ls -l /home/.zfs/snapshot/*/*/<test path>/snapshots/<id of the noted backup>

run as the main account over SFTP on port 23 from that host, and asks the
operator whether a line was listed. Where the operator answers yes, the
property is "as expected" with the evidence "the provider's snapshot holds the
pruned backup's snapshot file (main account's look)"; the restore of bytes out
of it is not shown, because only the person holds the repository's password
and it goes to no host; a restore of a person's repository from the box's
snapshots is the main account's hand step (box record `:115-117`). How the
operator logs in from `data` with the box's key is the site's (fundament's
backup role for the host); the block names the host and the account, and the
builder takes the key's path from that role, not from the operator. The look
waits for a provider snapshot taken after an earlier run, as today: on the
first day it is "not shown" and `--only pruned` shows it later.

**Option K1**, the kind in the bundle: a member `backup.provider_kind` written
by fundament, kept by pledge, read by the script. It costs a format change in
`doc/approval-formats.md` section 10, in pledge and in fundament, while formats
are to stay as they are (box record `:148-153`), and it protects nothing K2
does not: the Mac cannot see a quota either way, and the snapshot look is
better decided by what the account sees than by a kind that says nothing of
the sub-account's view. Not recommended.

DECIDED (mayor, 2026-12-18, D2): accepted with K2. The script needs no provider
kind; `mac_account_quota_holds` leaves the Mac's session at both kinds, with the
correction of the accepted record `a-mac-gets-its-backup-target-from-the-site-bundle`
that this needs; `pruned` goes by what the account's listing of the snapshot
directory returns, and by the main account's look where the directory is absent
or refused, every value filled in by the script. K1 is not taken.

### 3. The switch follows the session, as its own script

*Works out* the takeover record's point 5 and the session's package rules.

**Where it sits.** After the session's end: its parts, the first-backup part's
undo, the package's removal and the sweep. Not inside it, because:

- the switch needs the release's package installed **for keeps**: after it,
  preserve is the Mac's backup. The session removes the package at its end
  (`ci/hand-test/session.sh:1051-1056`), runs parts after that with no
  installed pledge about (`:1058`), and refuses to start with one installed
  (`:571-576`);
- under option B it cannot be undone: Atticus's key is deleted. It gets its
  own start and its own typed yes, not a part among the session's;
- it relies on what the session shows first: before Atticus is locked out,
  preserve's backup, restore, pinned host key and confined account are shown
  on this Mac against the same account and password (section 1).

**The order of the sitting**, at the next candidate:

1. Before the session (not counted in it): the sub-account and the site's
   statement, the bound key's line beside Atticus's, pledge set up from the
   bundle and enrolled, the package taken away (takeover record point 2;
   `ci/hand-test/session.sh:39-43`), and the Mac's table of the takeover
   record's point 6 answered from Atticus's settings.
2. `sh ci/hand-test/session.sh --rc 2`. Atticus stays the writer throughout:
   no gap. `first-backup-run.sh`'s look at the site's path records
   `wrong-password`.
3. The release's package installed for keeps (`doc/mvp-install.md`,
   section 2).
4. The switch: a new hand script beside the first backup's,
   `crates/p-reserve/mac/hand-test/switch-run.sh`, run once.

The session's last lines name step 3 and 4 with their commands where both
hold: the site's path answered `wrong-password` in this session's first-backup
record, and that record has `first`, `account` and `refusals` as expected for
this commit. The script finds both itself; the session asks nothing.

**What `switch-run.sh` does**, in the takeover record's order (point 5):

| Step | What | Who | Refuses and stops where |
|---|---|---|---|
| 0 | the start: a Mac, Terminal, not root; the installed package is of the checkout's commit (`pledge --version`); this commit's first-backup record with `first`, `account`, `refusals` as expected; `preserve snapshots site` answers `wrong-password` (B) | script | any of it does not hold. `ok` at the site's path: "already switched, or preserve's own: nothing to adopt". `no-repository`: "nothing to adopt; the first backup makes it" |
| 1 | preserve's launch agent stopped | script | |
| 2 | Atticus's scheduled backups and its prune off in Atticus, its agent left running; Atticus's last backup has ended | person, confirmed | the person says no |
| 3 | `pgrep -x restic` prints nothing, looked at for up to 10 minutes | script | a `restic` still runs |
| 4 | the person types `switch`; `preserve adopt site --retire --format json`, Atticus's password typed at preserve's own prompt (never by the script), the device owner's yes | person, script | adopt ends other than 0: nothing changed (adopt's step 3 and 4); the script says what it said |
| 5 | `preserve prune site --dry-run --format json`: per group of host and path the snapshots it would forget, shown; the person says whether to go on | person | the person says no: the daemon stays stopped, the script says how to set `[site.retention]` and that the script can run again (adopt is repeatable) |
| 6 | `preserve run --format json` with the person's own configuration; then preserve's launch agent started | script | the run is not `ok`: the agent is started anyway and the record says so |
| 7 | in Atticus: back up now; it ends with the repository refusing its password | person, confirmed | |

Before step 4 every stop starts preserve's agent again and says that Atticus
is to be switched on again in its settings. From step 4 on nothing is put back.

**Option A instead of B** changes steps 0, 4 and 7, not the order: step 0
looks for the same `wrong-password`; step 4 replaces preserve's
`repository-password` with Atticus's password (the verb that does it is not
designed); nothing is deleted, step 7 becomes "Atticus's schedule and prune
are off" (the person's look at Atticus's settings and `launchctl list`
filtered for Atticus), and the switch can be undone by switching Atticus on.
The test repository the session made then opens with no key preserve holds:
the next session's tell of section 1 stops at it ("cannot tell") and names
it, and the main account removes it by hand before that session. The script
never removes a repository it cannot open. Under B the password never changes
and section 1 holds before and after.

**What is recorded for `adopted_repository_opens_only_for_preserve`**, in
`~/procession-archives/hand-checks/switch-<time>.log`, as every hand check:
the property, the date, the commit, the macOS version (`sw_vers`), the
result, and: adopt's JSON record (repository id and version, the key ids
before and after, the id added and deleted, the number of snapshots, the
newest snapshot's time, host, paths, tags and `program_version`, whether a
parent was found); the dry run's counts per group and the person's yes; the
first run's outcome, duration, bytes added and whether it had a parent;
the person's answers to steps 2 and 7. No password, no key. Under A the
property's name and step 7 differ as above.

The property is not owed again by a change of code: the switch is once per
repository. A later session on this Mac finds the site's path open with
preserve's password and names nothing.

DECIDED (mayor, 2026-12-18, D3): accepted: the switch is its own script after
the session, with the package kept. It is not built with D1 and D2: it waits for
the operator's answer on the takeover's option A or B.

### 4. The minutes

Estimates, not measured. Today's figures from `ci/hand-test/session.sh:386-391`.

| Property or step | Today | At a box, with section 1 to 3 | Who shows it |
|---|---|---|---|
| first-backup part's start | 2 | 2 (the test target and the tell need nobody) | script |
| `first` | 3 | 3 | person and script |
| `account` | 3 | 2 (no quota question) | person reads the listing |
| `pruned`, a sub-account that sees the snapshots | 1 | 1 | script, the day after |
| `pruned`, the main account's look | none | 5 (one login on `data`, one listing) | operator at the site, the day after |
| the others of the part (`asks` to `loginitem`) | as listed | unchanged | as today |
| the package installed for keeps | none | 3 | operator, sudo |
| the switch: steps 2, 4, 5, 7 | none | 15 | person |
| the switch: step 6, the first run of the home | none | unattended; a full read of the home where adopt finds no parent, minutes where it finds one; adopt says which before | script |
| before the session: the takeover record's point 6 table | none | 10 | operator at Atticus's settings |
| before the session: the sub-account and its key line | none | 15 | operator in the provider's Console and as the main account |

**What only the operator's Mac shows:** Atticus's password, typed; that
Atticus's schedule and prune are off; that Atticus's next start is refused;
the judgement of the dry run's forget list; the device owner's yes; the
listing judged as the person's own. **What the script finds itself:** the
target and the test path, whether the site's path opens with preserve's
password, whether the test path holds only test snapshots, whether the
account sees `.zfs/snapshot`, the noted backup, the commit, the macOS version,
whether `restic` runs, whether a parent will be found. **What only the site's
side shows:** the main account's look, the snapshot plan of the box.

### Whose decision

- Section 1 works out the operator's direction and its acceptance: the mayor's.
- K2 against K1 works out the box record and changes the evidence of one hand
  check of an accepted record (`mac_account_quota_holds`): the mayor's.
- The switch as a step after the session, with the package kept, works out
  the session's package rules and the takeover record: the mayor's.
- A or B stays with the operator (the takeover record). This record holds
  for both; under A the test repository needs the main account's removal
  after the switch (section 3).

### Checks

Proposed, for the mayor to confirm as durable or not: the property
`hand_session_writes_nothing_at_the_sites_path`: in the test of
`first-backup-run.sh` (`crates/p-reserve/mac/hand-test/tests/`), every call of
preserve that writes (`reprovision`, `run`, `prune` without `--dry-run`, the
daemon's started agent) runs while pledge's copy names the test path, and a
run interrupted at each step leaves the person's `site.json` restored. A
property that always holds goes to the mayor as a proposal for `invariants/`,
not into a file.

## Consequences

- No step of the session writes at `backup.path`; the switch is the one step
  that does, and it is its own script.
- The account holds a second, small repository of the person's.
- `account` asks one question less; `mac_account_quota_holds` is shown by the
  site's probe at a `zfs-host` and by nothing at a box.
- On a Mac switched to preserve, the package stays installed. A later
  candidate's session refuses to start with it (`ci/hand-test/session.sh:571-576`),
  and taking it away stops the Mac's backups for the session's length. How a
  session runs on such a Mac (an upgrade in place) is open and not decided
  here.

### Not verified

That a sub-account can make a directory beside its path; whether port 23
shows `.zfs` to a sub-account; the main account's path to the snapshots as
`/home/.zfs/snapshot` (box record `:48`); how host `data` logs in to the box;
that `rustic_core` 0.14.0 writes nothing on a read at the box; every minute.
