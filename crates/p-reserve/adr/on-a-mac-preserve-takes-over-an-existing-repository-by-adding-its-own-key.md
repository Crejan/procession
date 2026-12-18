---
id: on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key
title: On a Mac preserve takes over an existing repository by adding its own key with the old password, given once, and the old key goes at the switch
date: 2026-12-18
status: accepted
---

# On a Mac preserve takes over an existing repository by adding its own key with the old password, given once, and the old key goes at the switch

Accepted on 2026-12-18 by the operator, option B.

Sources are `path:line` on procession `agent/main` at `82dfb2d`, c-it-work
`agent/main` at `2e6d349` and the crate `rustic_core` 0.14.0, the version
`Cargo.lock` pins. A path of c-it-work is named with the project first.
Nothing was built or run, and nothing here was seen on a Mac: what Atticus
does is known in procession only from the operator's reading of its source
(`crates/p-reserve/SPEC.md:484-485`). Each point says whether it **works out**
an accepted record or the SPEC, or is **new**.

## Context

The operator's direction of 2026-12-18: at c-it-work the operator's Mac moves
from Atticus to preserve, and the Atticus repository on the Hetzner Storage
Box is continued by preserve, not replaced: one switch of the writer, nothing
uploaded again, and no gap in the Mac's backup. The SPEC already says that an
existing Atticus repository is opened as it is and that a repository has one
program that prunes, switched in one step (`crates/p-reserve/SPEC.md:1160-1170`).

What is built and decided for a Mac assumes a repository that preserve makes:

- The target comes from the site bundle's `backup` object through pledge:
  host, port, `backup.user` (the account), `backup.path` (relative, no `.` or
  `..`) and the host key (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:79-90`).
  Each person's Mac has one repository and one account at the provider,
  confined to its path (`:152-155`, `:219-221`, hand check
  `mac_account_is_confined_to_its_path`, `:264`).
- pledge makes the bound key at setup and names it in the enrolment request;
  a pledge that holds its keys in files refuses a bundle with `backup`
  (`doc/adr/a-macs-backup-key-travels-in-the-enrolment-request.md:129-145`).
- `preserve target-from-site` writes the repository password, 32 random
  bytes, into `repository-password` in preserve's state directory (0600),
  shows it once, and never replaces a password that is there
  (`crates/p-reserve/SPEC.md:344-361`; the operator's rule of 2026-12-06 that
  only the person holds it, `doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:181-190`).
- `reprovision` initialises only a repository proven absent
  (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:197-199`).
  On an existing Atticus repository preserve's new password opens no key, so
  every verb ends `wrong-password` and nothing is written. Nothing is
  initialised over it, but preserve can never back up to it either.

What c-it-work records:

- The key with the comment `atticus-sep` is in the operator's login `keys`
  (c-it-work `home/persons.yml:14-15`), whose header calls it "the Secure
  Enclave key for hands-on work", root by key on every host
  (`home/persons.yml:1-4`). It is not one of the approval keys: those are the
  four `pledge ...` keys (`home/persons.yml:17-21`). It is the key Atticus
  made in the Secure Enclave and offers through its own in-process SSH agent
  (`crates/p-reserve/SPEC.md:10-11`).
- The Storage Box is the account `u655117`, port 23
  (c-it-work `home/site.yml:32-33`); the hosts' repository is `restic/data`
  in that account (`home/backups.yml:7`), written by `data`. The site states
  no Mac backup for any person, and where Atticus's repository lies in the
  box, under which account, is not in c-it-work.
- The box's host key is Ed25519 (c-it-work `hand/provider-host-keys.sh:69`),
  a type `backup.host_key` takes.

What the engine offers: `rustic_core` 0.14.0 has `Repository::add_key`,
`key_id` (the key a repository was opened with) and `delete_key`
(`src/repository.rs:697`, `:741`, `:769`), and reads `program_version` from a
snapshot (`src/repofile/snapshotfile.rs:360`). preserve records a Mac's
snapshot under the files' own paths, the home (`crates/p-reserve-core/src/engine.rs:325-326`,
`crates/p-reserve-core/src/rustic.rs:301-302`), with the Mac's host name;
its prune groups snapshots by host and path and keeps the newest of each group
(`crates/p-reserve-core/src/rustic.rs:460-461`, `crates/p-reserve/SPEC.md:698-699`).

## Decision

### The options for the password

| Option | What it protects | What it costs | What it leaves open |
|---|---|---|---|
| A. The person types Atticus's password once and it becomes preserve's `repository-password` | nothing more than today | a request that replaces the password file, against "a password that is there is never replaced" (`crates/p-reserve/SPEC.md:360-361`) | the same password stays in Atticus's keeping: Atticus can still open, back up and prune after the switch, and only Atticus's own settings stand between it and a second pruner |
| B. The person types Atticus's password once; preserve opens the repository with it, adds a key for its own password (the one `target-from-site` made and showed), proves its own key opens it, and at the switch deletes the key the old password opened | the rule of one pruner, by the repository itself: after the switch Atticus opens nothing, whatever its schedule does; the operator's rule that only the person holds the password | one verb in preserve, on three calls `rustic_core` has | Atticus cannot read the repository afterwards (below, point 5) |
| C. A new repository | nothing of the direction | everything uploaded again | refused by the direction |

**Recommended: B.** It keeps every built rule (the password made once, shown
once, never replaced) and makes "Atticus no longer prunes" a property of the
repository instead of a promise of Atticus's settings, which procession has
never seen.

### 1. How preserve comes to an existing repository

*New*, within `crates/p-reserve/SPEC.md:1160-1170`.

- **`preserve adopt site [--format json]`**, on macOS only (elsewhere
  `unsupported`: a host's repository keeps the password file fundament
  delivers, `doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`
  section 3). A verb of the command line; no request on the socket in this
  piece (the app's own setup code is deferred by the operator on 2026-12-18,
  so the person runs it in Terminal in the switch step).
- **The old password** is read once: from the terminal without echo where
  standard input is a terminal, else one line of standard input, at most
  1 KiB. Never an argument or an environment variable, never written, never
  in a log, event, job or record. Empty is refused.
- **Before anything**, as `ls` and `restore` do, it asks the device owner's
  yes (`crates/p-reserve/SPEC.md:272-276`): it changes who can open the
  person's backups.
- **What it does**, in order, with the target from pledge as every verb
  (`crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md`, point 2):
  1. preserve's own `repository-password` must be there (else `not-run`,
     naming `target-from-site`, as `crates/p-reserve/SPEC.md:347-348`).
  2. A repository proven absent is `no-repository`: nothing to adopt; the
     ordinary first backup initialises it.
  3. It opens the repository with the old password. A password that opens
     no key is `wrong-password` and nothing changes.
  4. Where preserve's own password does not open it yet, it adds a key for
     that password (`add_key`), then opens the repository again with
     preserve's password alone. Only when that succeeds does it go on.
  5. With `--retire`, and only then, it deletes the key the old password
     opened (`key_id`, `delete_key`), unless that is the key preserve's
     password opens. This is the switch's step (point 5). Without
     `--retire` the old key stays and Atticus keeps writing.
  6. It is repeatable: a second run with the same old password adds nothing
     and, with `--retire`, deletes the old key if it is still there.
- **It never initialises, never replaces `repository-password`, and never
  deletes a key other than the one the old password opened.** Other keys of
  the repository stay and are counted in the output.
- **What it shows** (and the JSON record `adopt`): the repository's id and
  version; the keys before and after, with the id added and the id deleted;
  the number of snapshots; for the newest snapshot its time, host, paths, tags
  and `program_version`; whether preserve's next backup of `home` finds a
  parent (host and path equal), and which. No value of a key or password.
- **Outcomes and exit codes** as the other verbs: 0 done, 3 failed with
  `no-repository`, `wrong-password`, `failed` or `not-run`, 4 usage.

### 2. The account and the key

*Works out* points 5 and "What the site delivers" 2 and 3 of
`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md`.

- `atticus-sep` is Atticus's Secure Enclave key, served by Atticus's agent;
  c-it-work authorises it as the operator's hands-on login on every host
  (c-it-work `home/persons.yml:1-4`, `:15`). Whether Atticus also logs in to
  the Storage Box with it is not in any repository.
- **pledge and Atticus share no key, no keychain item and no socket.** They
  share the Developer ID team they are signed with
  (`crates/p-ledge/adr/mac-key-handles-and-the-identity-on-the-same-mac.md:49-51`).
  pledge admits preserve by team and identifier together
  (`doc/adr/a-macs-backup-key-travels-in-the-enrolment-request.md:136-138`),
  so the shared team admits no Atticus code.
- **The consequence for the switch**: Atticus's agent must keep serving
  `atticus-sep` after the switch, or the operator loses that login on every
  host (the second key of the row, `ssh-ed25519 ... jancre@locutus.local`,
  `home/persons.yml:16`, stays). The switch therefore turns off Atticus's
  backups and its prune, not the app (point 5).
- **The account preserve logs in to** must hold the Mac's repository and
  nothing else: the hosts' repository `restic/data` lies in the main account
  `u655117` (c-it-work `home/backups.yml:7`, `home/site.yml:32-33`), and a
  bound key there could delete it. So `backup.user` is a sub-account of the
  box whose base directory holds only the Mac's repository, and
  `backup.path` the repository's directory in it. Where Atticus's repository
  lies directly in the main account's home, it is first renamed into a
  directory of its own (one rename on the box, at the switch, while Atticus
  stands still), since `backup.path` cannot be `.`.
- **The order of the hand steps**, so that neither program is locked out
  before the switch: the sub-account is made and the site states the Mac's
  backup for the operator (`backup.user`, `backup.path`, the box's host key
  line, port 23); an invitation and `pledge setup` again with a release's
  pledge whose keys are in the holder (a pledge with keys in files refuses
  the bundle); `fundament person enrol` writes `mac_backup.key`; the bound
  key's line goes into the sub-account's authorized keys **beside** whatever
  Atticus logs in with, which stays where it is. Then
  `preserve target-from-site` (the password shown once, into the operator's
  password manager) and `preserve snapshots site`, whose `wrong-password` is
  the expected answer: it proves the bound key logs in, the host key holds and
  the path holds a repository, while Atticus still writes.

### 3. The parent, tags and Atticus's mount paths

*Works out* `crates/p-reserve/SPEC.md:1160-1161` ("nothing is uploaded again").

- preserve records the home under its own path (`/Users/<login>`) and the
  Mac's host name, and finds a parent only among snapshots of the same host
  and path. Whether Atticus's snapshots carry that host and those paths
  depends on how Atticus calls restic; procession does not know. If Atticus
  backed up the mount of its local snapshot under the mount's path, no parent
  is found.
- **Without a parent nothing is uploaded again**: the first backup reads and
  chunks every file once, and every chunk the repository holds is found by
  its hash and not stored again (the chunker's parameters are the
  repository's). The cost is the time of one full read of the home, not the
  upload. With a parent it reads only what changed. `adopt` says which case
  holds before the first backup.
- **Tags**: preserve tags its snapshots with the source's name, `home`.
  Atticus's snapshots keep their tags; preserve's prune does not group by tag
  (`crates/p-reserve-core/src/rustic.rs:460-461`).
- **Snapshots of Atticus's mount paths** form their own groups by host and
  path. If every Atticus snapshot has a path of its own (a mount path that
  changes per run), each is the newest of its group and no prune of preserve
  ever forgets one; they stay until the person removes them. If they share
  one path, they are one group and are thinned by the rules (point 4).

### 4. Retention over Atticus's snapshots

*Works out* `crates/p-reserve/SPEC.md:532-539` and `:698-699`.

- preserve's prune applies the Mac's retention (the site's from the bundle,
  else the file's `[site.retention]`, else the preset Standard) to every
  group of the repository, Atticus's included. After the switch Atticus's
  groups no longer grow: the first prune forgets of them what the rules do not
  keep, and later prunes forget nothing more of them, except by
  `keep_within_days`, which counts from a group's newest snapshot and so stays
  put as well. The newest snapshot of each group is always kept.
- **No confirmation is built.** The switch step runs `preserve prune site
  --dry-run` after `adopt` and before preserve's first backup, and the
  operator reads the snapshots it would forget. Where something must stay,
  the operator sets `[site.retention]` (or the site states `backup.retention`)
  before going on. A dry run writes nothing (`crates/p-reserve/SPEC.md:701-702`),
  so it is allowed while Atticus is still the writer.
- c-it-work states no `backup.retention` today; without one the preset
  Standard holds: `keep_hourly = 48`, `keep_daily = 14`, `keep_weekly = 12`,
  `keep_monthly = "unlimited"` (`crates/p-reserve/SPEC.md:534-535`).

### 5. The switch as one step

*Works out* the one-step rule of `crates/p-reserve/SPEC.md:1167-1170`.

In one sitting on the Mac, in this order:

1. preserve's daemon is stopped (its launch agent), so that no scheduled
   backup or prune starts between the steps.
2. Atticus's scheduled backups and its own prune are turned off in Atticus,
   and Atticus's agent keeps running (point 2). Atticus's last backup has
   ended.
3. The check: no `restic` process runs (`pgrep -x restic` prints nothing).
4. `preserve adopt site --retire`: preserve's key is there and proven, and
   the key Atticus opens the repository with is deleted. From here on every
   start of Atticus fails to open the repository: it can neither back up nor
   prune, whatever its launch agents do. This is the check that one program
   prunes; it does not rest on Atticus's settings.
5. `preserve prune site --dry-run` (point 4), read by the operator.
6. preserve's first backup (`preserve run`), then the daemon is started
   again. The gap is from Atticus's last snapshot to the end of this run.

**May Atticus keep reading?** No, under option B: with its key deleted it
opens nothing. Browsing and restoring are preserve's (`ls`, `restore`, each
with the device owner's yes). Giving Atticus preserve's password would let it
prune again and is not done. Keeping the old key until later (no
`--retire`) would keep Atticus reading but leave the one-pruner rule to
Atticus's settings: that is a risk only the operator can take, and this record
does not propose it.

A restic process that is mid-run when the key is deleted keeps the master key
it already holds; that is why step 3 comes before step 4.

### 6. The evidence this needs beyond P11

P11 (`doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`
section 8) runs preserve's writing beside restic 0.18.0 in the guest. The
takeover needs in addition, in the guest with restic from the distribution's
archive as P11 has it:

- a key added by `rustic_core` opens the repository for restic (`restic key
  list`, `restic snapshots` with that password), and restic still opens with
  its own key until that is deleted;
- after `delete_key`, restic with the old password is refused and changes
  nothing;
- preserve's first backup over snapshots restic wrote of the same tree under
  another path uploads no data blob the repository holds (the added bytes
  near zero).

And on the operator's Mac, each answered by one command or one look, before
the switch is written as a step:

| What is not known | What answers it |
|---|---|
| which restic Atticus writes with | `adopt`'s `program_version` of the newest snapshot (restic records it since 0.17); empty: an older restic, then the version of the binary in Atticus's app bundle |
| the host and paths Atticus's snapshots carry, and whether they change per run | `adopt`'s output, or `preserve snapshots site` once preserve's key is added |
| the account and path of Atticus's repository, and the key it logs in with | Atticus's settings (its profile's repository and key) |
| whether Atticus's backups and prune can be turned off with its agent still running, and where | Atticus's settings; whether its launch agents are more than the app: `launchctl list` filtered for Atticus |
| macOS metadata (the SPEC's open row, `crates/p-reserve/SPEC.md:1193`) | the first backup's file of a home with extended attributes, restored by preserve and compared with `xattr -l`; not needed for the switch itself, needed before a restore is relied on |

### Whose decision

Option B is decided (the operator, 2026-12-18). The choice between A and B, and that Atticus does not keep reading, set what
protects the Mac's history against a second pruner: a risk the operator owns,
within the operator's own direction of 2026-12-18. The sub-account (point 2)
works out the accepted rule of one confined account per person and is the
mayor's. The rest works out the SPEC and the accepted records.

### Hand check

At the switch, by the operator, recorded with date, commit, macOS version and
result:

- `adopted_repository_opens_only_for_preserve`: after step 4, `preserve
  snapshots site` lists the snapshots Atticus wrote; Atticus's next start
  ends with its repository refusing the password; the first `preserve run`
  adds no more than what changed since Atticus's last snapshot.

### Pieces to build

1. preserve: `adopt` with `--retire`, its output and JSON record, its
   refusals; tested on Linux against a local repository restic wrote, with
   the platform as a parameter, as the target's other verbs are.
2. The compatibility runs of point 6 in the guest, with P11.
3. c-it-work: the operator's Mac backup in the model (the sub-account, path,
   host key line, port), as "What the site delivers" asks; the sub-account
   itself as a named hand step.
4. The switch step of point 5 in the operator's hand session, written after
   the Mac has answered the table of point 6.

## Consequences

- The direction's "nothing is uploaded again" holds with or without a parent;
  the first backup's duration depends on Atticus's paths.
- Atticus's snapshots stay readable through preserve, and are thinned once by
  preserve's retention where they share a path.
- The operator's hands-on key `atticus-sep` lives on with Atticus's agent; a
  later removal of Atticus is its own step, which must first move that login
  to another key.
