---
id: a-mac-gets-its-backup-target-from-the-site-bundle
title: A Mac gets its backup target from the site bundle; pledge keeps it and preserve's app reads it from control.sock
date: 2026-12-07
status: accepted
---

# A Mac gets its backup target from the site bundle; pledge keeps it and preserve's app reads it from control.sock

Accepted on 2026-12-07 by the mayor, as working out dai's decision on
off-site backup (dai `main/doc/decisions.md:21`),
[`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)
and `crates/p-ledge/SPEC.md` sections 2 and 9: with the host key line in the
object and the two freshness limits travelling in it. Step 7 of the setup is
replaced by point 5 of
[`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md) (a
target comes from pledge, never from the peer). Setup step 6 holds the
operator's answer of 2026-12-06. Point 2's last sentence (pledge makes no key
for the backup at setup), `keys.create` for preserve's app in point 4 and setup
steps 3 to 5 are replaced by points 2 to 4 of
[`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md),
accepted 2026-12-07: pledge makes the bound key at setup and sends it in the
enrolment request.

Sources are `path:line` on procession `agent/main` at `8c4ffc0`, fundament
`agent/main` at `1c9ada12` and dai `agent/main` at `c6c05e8`; a path of
fundament or dai is named with its project first. Nothing was built or run.
Each point of the decision says whether it **works out** an accepted record
or a SPEC (with the place), or is **new**.

## Context

preserve on a Mac needs a target: a host, a port, an account, the path of
the repository, the server's host key pinned with strict checking
(`crates/p-reserve/SPEC.md:300`), a bound key of pledge for that login, and a
repository password. Today nothing carries the site's target to a Mac: the
successor of Atticus's `.attic` profile is open
(`crates/p-reserve/SPEC.md:314`, `:473`), a `[[target]]` has `name`,
`repository`, `password_file` and `options` and no member for a host key
(`crates/p-reserve/SPEC.md:248-249`), and the site bundle carries the person,
the site, the broker, the anchors and `vpn`, nothing for a backup
(`doc/approval-formats.md:465-485`).

The provider's host carries no certificate of the site's SSH CA, so the
bundle's `ssh_ca` (`doc/approval-formats.md:477`) cannot vouch for it: the
key itself must be pinned. fundament already records it per repository as a
host key line, pinned and never scanned (fundament
`doc/model/storage.md:287-288`, `:518`). pledge fixes a bound key's login by
the host key's fingerprint, always (`crates/p-ledge/SPEC.md:174-177`,
`crates/p-ledge/src/control.rs:528-529`), so the one value serves preserve's
pin and pledge's bound key.

The site bundle is the one document a person's machine gets from the site
with a tag under a code given by another channel
(`doc/approval-formats.md:451-455`, `:521-528`): a value in it arrives
authenticated as the site's. The `vpn` member came into it for that reason
(`doc/approval-formats.md:509-514`).

The accepted record of the two Mac apps admits preserve's app on pledge's
`control.sock` for exactly `keys.create` of a bound key and `keys.list`
(`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:33-35`;
`crates/p-ledge/SPEC.md:822-825`); that part was the designer's
(`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:28`). The rule per
command and peer is not built: `control.sock` dispatches every command to
every peer that passes its checks (`crates/p-ledge/src/control.rs:378-418`).

dai's model has no Mac and no backup of a person's machine. Its operator
decided "off-site backup at rsync.net (a ZFS account, restic repositories per
source)" (dai `main/doc/decisions.md:21`); its plan reads "one chroot account
per source on the provider" (dai `main/backups.yml:13-16`); the provider is a
`zfs-host` whose host, login and dataset are open facts (dai
`main/site.yml:47-50`).

## Decision

1. **The site bundle gains an optional `backup` object.** New. Its members,
   in this order, for `doc/approval-formats.md`, section 10:

   | Member | Type | Meaning |
   |---|---|---|
   | `backup` | object, optional | where this person's Mac backs up. It holds no key of the person and no password |
   | `backup.host` | string | the provider's DNS name |
   | `backup.port` | number | the SSH port, 1 to 65535 |
   | `backup.user` | string | the account at the provider for this person, a plain word as a bound key's user is (`crates/p-ledge/src/control.rs:527`) |
   | `backup.path` | string | the repository's path in the account: relative, `/`-separated, no empty segment, no `.` or `..` |
   | `backup.host_key` | string | the provider's host key, one key line (`doc/approval-formats.md:487-488`) |
   | `backup.fresh_within_hours` | number | the hours within which this Mac's last backup counts as fresh, 1 to 8760 |
   | `backup.stale_after_hours` | number | the hours after which it is stale, above `fresh_within_hours`, at most 8760 |

   - **The host key, not its fingerprint.** The mayor's cut named the
     fingerprint; a pinned `known_hosts` with strict checking needs the key
     itself, and fundament records the key line already (fundament
     `doc/model/storage.md:518`). pledge derives the fingerprint (SHA-256, as
     `is_fingerprint` reads it, `crates/p-ledge/src/control.rs:529`) and fixes
     the bound key to it. My choice; works out
     `crates/p-reserve/SPEC.md:300` and `crates/p-ledge/SPEC.md:174-177`.
   - **The key types** are those of a key line, Ed25519 or ECDSA P-256
     (`doc/approval-formats.md:487-488`). Whether the provider offers one of
     them is not verified (below, "What is left open").
   - **Not an anchor, and never one of them.** `backup.host_key` vouches for
     one server only and certifies nothing. A bundle in which it is the same
     key as `ssh_ca`, `approvals_ca`, the key of `tls_root` or of
     `vpn.client_ca` is refused. Works out `doc/approval-formats.md:489-493`.
   - **Per person.** `user` and `path` are this person's; the rest is the
     site's. An absent `backup` is left out, never `null`, as for `vpn`
     (`doc/approval-formats.md:508`).
   - **Freshness from the site.** preserve's limits assume a daily schedule
     (`crates/p-reserve/SPEC.md:175-178`); a laptop is closed for days. The
     site states the limits once and both the Mac's `health` and any check
     of the site judge by the same values.
   - **Older readers.** pledge refuses a member it does not know
     (`crates/p-ledge/src/site_bundle.rs:115-116`, the reader ends with
     `finish`). The site project writes `backup` only where the release it
     pins (`release.tag`, `doc/approval-formats.md:478`) reads it.

2. **pledge checks it and keeps it.** New; follows the `vpn` member's form
   (`crates/p-ledge/SPEC.md:900-912`). `pledge serve` reads `backup` with the
   rest of the bundle, after the tag (`crates/p-ledge/SPEC.md:857-858`), and
   refuses the whole bundle where a member breaks the table above. After the
   record entry of a setup or a setup again (`crates/p-ledge/SPEC.md:891`,
   `:988`) it writes `backup/site.json`: the site, the person and the `backup`
   members, exactly 0600 in a directory of mode 0700, written atomically and
   synced; a file that is not as pledge wrote it is not used. A setup again
   from a bundle that says the same writes nothing; one that says something
   else replaces the file and records it; a bundle without `backup` leaves
   the file as it is. The record entry `setup` and `setup-again` name whether
   the bundle had `backup` and the host key's fingerprint. pledge makes no key
   for the backup at setup: the bound key is made later, by the person, for
   the program (point 4).

3. **`control.sock` gains one read command, `backup.target`.** New. No
   arguments. The reply: `site`, `person`, the members of point 1 and
   `host_key_fingerprint`, as pledge kept them; where pledge keeps none, the
   error `no-backup`. It asks nothing, makes nothing and writes no record
   entry, as `keys.list` (`crates/p-ledge/src/control.rs:385`). Paths stay
   pledge's: the reply names no file (requirement 10 of
   `doc/adr/mac-apps-from-atticus-behind-the-sockets.md:59`). `status`
   lists it among the commands (requirement 9, `:57-58`).

4. **The peer rule widens by this one command.** New; it widens the rule of
   `doc/adr/mac-apps-from-atticus-behind-the-sockets.md:33-35`, which was the
   designer's part (`:28`). preserve's app is admitted on `control.sock` for
   exactly `keys.create` of a bound key, `keys.list`, `status` and
   `backup.target`, and the daemon (`de.c-it-work.procession.preserve`) for
   `backup.target` only (point 5.3 of `what-widens-on-preserves-socket`).
   `backup.target` reads what the site sent the person and widens nothing, so
   it needs no check beyond the peer's code signature; what widens (making
   the bound key) keeps pledge's presence check (requirement 8, `:55-56`).
   The correction the apps record then needs is written below
   ("Consequences").

5. **Where a Mac's backup goes.** Works out dai `main/doc/decisions.md:21`
   and dai `main/backups.yml:13` (the mayor's reading, and mine in the cut):
   each person's Mac is one source, with one repository and one account at
   the site's off-site provider, keyed by the login. One machine per person
   (`crates/p-ledge/SPEC.md:187`), so one account per person.

6. **The account can write and delete; the Mac prunes.** Decided by the
   mayor, as the site's model does for its own sources (each source prunes
   its own repository, dai `main/backups.yml:28-33`, and the provider's
   snapshots hold the history). Works out `crates/p-reserve/SPEC.md:313`
   (automatic retention after a backup). The history against a Mac that is
   taken over rests on the provider's snapshots of the account (below).

7. **Setup on the Mac, in order.** Works out
   `crates/p-ledge/SPEC.md:1248-1249` and `:183-186`; replaces the `.attic`
   profile of `crates/p-reserve/SPEC.md:314` for a site's Mac.

   1. The person sets pledge up from a bundle with `backup` (the existing
      flow, `crates/p-ledge/SPEC.md:837-898`); pledge keeps it (point 2).
   2. preserve's app asks `backup.target`. `no-backup`: the app says the site
      has stated no backup for this person and stops.
   3. The app asks `keys.create` with purpose `bound`, program preserve, user
      `backup.user` and the host key's fingerprint
      (`crates/p-ledge/src/control.rs:524-543`); pledge asks the person.
   4. The app shows the bound key's public half as one `authorized_keys` line
      and says to send it to an administrator. It is public; any channel
      serves.
   5. An administrator enters it in the site's model; a converge installs it
      into the account's authorized keys (point 8).
   6. **preserve makes the repository password** from the system's random
      source and writes it to its `password_file`, exactly 0600
      (`crates/p-reserve/SPEC.md:250-252`); never into the bundle, a
      configuration, an argument or a record. Then it shows it once, for
      the person's password manager, and keeps no other copy. Decided by the
      operator on 2026-12-06, verbatim: "a. Only the person holds the
      repository password of a Mac's backup, in the person's own password
      manager; no copy in dai's secret store. The setup shows it once for
      that." There is no copy in a site's store and no hand step for one.
   7. The app asks the daemon `target.from-site`; the daemon itself asks
      pledge `backup.target` and takes the values from pledge before each
      run, never from the app or another peer (point 5 of
      [`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md),
      which replaces this step as drafted). preserve's SFTP backend writes
      the host key into a `known_hosts` of its own with strict checking
      (`p_reserve_core::sftp::SftpBackend`, built since).
   8. The first backup: `reprovision` initialises the repository only where
      it is proven absent (`crates/p-reserve/SPEC.md:298-299`), then a run.
      Until the key is installed the login fails, and the app says it waits
      for the administrator; preserve switches to the bound key only then
      (`crates/p-ledge/SPEC.md:184-186`).

### What the site delivers

What fundament builds from (its work follows this record) and dai states.

1. **The model: a Mac's backup per person.** The site states once, not in a
   row per person: the provider, the account's name and the repository's
   path as functions of the login, the quota per account, and the two
   freshness limits. Per person: whether they have a Mac backed up, and the
   bound key's public half once setup has shown it. Today a repository is a
   named row with `provider`, `path`, `account` and `known_hosts` (fundament
   `doc/model/storage.md:518-519`); a provider of kind `zfs-host` states
   `host`, `admin_login`, `dataset` and optionally `snapshot_ttl`, `accounts`,
   `telemetry_command` (fundament
   `python/model/src/fundament_model/load_storage.py:54-58`). The form is
   fundament's; the host key line is the same `known_hosts` value the site
   already records for its own repositories.
2. **The account, confined, with a quota.** One account per person at the
   provider, confined to its path (a chroot, as dai `main/backups.yml:13`),
   with a quota. Today the provider's own setup (accounts, chroots,
   snapshots, authorizing keys) is no product step (fundament
   `doc/model/storage.md:300-301`, `:522`). New in fundament: the account per
   person and its quota, or a named hand step where the provider allows no
   other way.
3. **The bound key into the account's authorized keys**, by a converge, after
   an administrator entered the line from setup step 4. New in fundament
   (today by hand, fundament `doc/model/storage.md:522`). The line's form is
   the one fundament reads for a person's keys (fundament
   `doc/model/people.md:198`). Removing it at offboarding belongs to the
   same step.
4. **The bundle's `backup` object.** fundament writes the bundle in
   `fundament person invite` (fundament
   `python/cli/src/fundament_cli/person.py:170-200`): `setup_members(site)`
   gives what the bundle says of the site, the same for every person
   (fundament `python/model/src/fundament_model/approvals.py:330-370`), and
   `invite` adds the person's own (`:184-185`). The places:
   - fundament `python/cli/src/fundament_cli/enrolment.py:165-181`,
     `BUNDLE_MEMBERS`: a `backup` object with `required=False`, after `vpn`,
     with the checks of point 1;
   - fundament `python/cli/src/fundament_cli/person.py:179-187`: `invite`
     adds `backup` for this login beside `members`, and its record says
     whether it did, as it says `vpn` (`:82`, `:187`);
   - the per-person query that gives the object beside `backups_on`
     (fundament `doc/model/storage.md:261`), refusing where the site has no
     host key line, and where the pinned release does not read `backup`;
   - fundament `doc/model/approvals.md:413-430` (what `invite` writes), and
     fundament `doc/operate/add-person.md:136` (the invite step), plus a
     step after it: enter the bound key's line from the person's Mac.
5. **The freshness limits for a laptop**, the two numbers of point 1, stated
   by the site. Their values are the site's; none is proposed here.
6. **The provider's snapshots of the account and how long they are kept**,
   as a site fact: the history behind decision 6.

### Hand checks

By the operator, on a Mac and the real provider, each for the commit it is
run on; the instructions are prepared with the hand script of preserve's
first backup and restore.

- `mac_backup_logs_in_only_to_the_pinned_host`: with a bundle whose
  `backup.host_key` is another key, preserve's first backup is refused before
  any login; with the site's bundle it succeeds.
- `mac_account_is_confined_to_its_path`: with the person's bound key, a login
  to the account lists nothing outside its own path and reaches no other
  person's repository.
- `mac_account_quota_holds`: the account's quota is the one the site states,
  as the provider reports it.
- `provider_snapshot_holds_what_a_mac_pruned`: a snapshot the Mac forgot and
  pruned is still readable from the provider's snapshot of the account.
- `bound_key_serves_only_preserve`: another program of the same person,
  through pledge's agent socket, gets no login to the account.

### Pieces to build, in order

1. **The formats**: `doc/approval-formats.md` section 10 gains the `backup`
   object and its rules (point 1), with a worked example bundle beside
   `crates/p-ledge/contrib/eva-lab.pledge`.
2. **pledge**: reading and checking `backup`
   (`crates/p-ledge/src/site_bundle.rs:115-133`), keeping `backup/site.json`
   at setup and setup again, the record entry's members, `backup.target` on
   `control.sock`, and in `crates/p-ledge/SPEC.md` sections 7 and 9. The rule
   per command and peer itself is the cut's piece of `control.sock`'s
   requirements; it names three commands for preserve's app.
3. **fundament**: What the site delivers 1 to 4, in its own repository.
4. **preserve**: the site's target through `target.from-site`, its values
   from pledge before each run, and the SFTP backend that pins its host key
   (the cut's piece 10).
5. **preserve's app**: the setup flow of point 7 (the cut's piece 22).
6. **dai**: its model's rows for the persons' Macs, the host key line, the
   limits and the provider's snapshot retention.

## Consequences

- A site's value reaches a Mac only through the tagged bundle; a new target
  needs a new invitation (an invite and a setup again), as a new VPN does.
- Entered on acceptance: the apps record's `## Corrections` names
  `backup.target` (and `status`) beside `keys.create` of a bound key and
  `keys.list`, and `crates/p-ledge/SPEC.md` section 7 ("The rule per command
  and peer") names it for preserve's app and its daemon.
- `crates/p-reserve/SPEC.md:473` (the profile format) is answered for a
  site's Mac; a Mac without a site still has none.

### What is left open

- **A Mac that is taken over can delete its own backups** down to what the
  provider's snapshots of the account still hold (decision 6). How long the
  provider keeps them is a site fact: dai's provider states no
  `snapshot_ttl` (dai `main/site.yml:49-50`); at rsync.net it is not
  verified. The password alone does not protect the history: whoever holds
  the Mac holds the password file too.
- **The provider's host key type.** Ed25519 or ECDSA P-256 only (point 1);
  whether rsync.net offers one is not verified. If it offers only RSA, the
  key types of `backup.host_key` alone widen, in point 1's table and nowhere
  else.
- **The provider's accounts by a converge.** Whether rsync.net lets an admin
  login create a confined account with a quota and write its authorized keys
  is not verified; where it does not, What the site delivers 2 and 3 are
  named hand steps.
- **Within the person's own user**, a process that is not the signed app
  cannot hand preserve a target over its socket: no request carries a
  target's values (point 5 of
  [`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md)).
  A target written into preserve's configuration is the draft
  [`on-a-mac-preserve-backs-up-only-to-the-sites-target`](../../crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md).
- **The cost** of an account per person at the provider is the site's.

## Corrections

- 2026-12-07: setup step 6 says preserve writes the repository password to
  "its `password_file`" (`crates/p-reserve/SPEC.md`, a member of a
  configuration's target). On a Mac that file is preserve's own fixed path
  in its state directory, no member of the configuration, and the site's
  target names none:
  [`on-a-mac-preserve-backs-up-only-to-the-sites-target`](../../crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md),
  accepted 2026-12-07, point 3. Under "What is left open", the target
  written into preserve's configuration is answered there: on a Mac it is
  refused at load. The hand check `bound_key_serves_only_preserve` is worked
  out by
  [`preserves-bound-key-only-over-xpc`](preserves-bound-key-only-over-xpc.md),
  accepted 2026-12-07: pledge offers that key only over its XPC service to
  the signed preserve, and the check is run as that record's
  `bound_key_not_on_agent_sock` and `bound_service_serves_only_preserve`.
  The decision is unchanged.
- 2026-12-07: point 2's last sentence, point 4's `keys.create` for preserve's
  app and setup steps 3 to 5 no longer say what holds:
  [`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md),
  accepted 2026-12-07, replaces them, as named at the head of this record.
- 2026-12-07: point 4 and the title name `control.sock` as where the target is
  read. That holds for preserve's app. preserve's daemon and command line ask
  over pledge's Mach service `de.c-it-work.procession.pledge.target` and may
  call no command of `control.sock`:
  [`preserve-asks-pledge-for-its-target-over-xpc`](preserve-asks-pledge-for-its-target-over-xpc.md),
  accepted 2026-12-07. The decision is unchanged.
- 2026-12-08: setup step 8 says that until the key is installed the app says
  it waits for the administrator. preserve's socket gives a refused login key
  only as `failed`, as an unreachable server does
  (`crates/p-reserve/SPEC.md`), so the app cannot know that this is why. It
  says that the backup could not reach the site's server and that the site
  installs a new Mac's key after enrolment; no cause is added to the daemon.
  The decision is unchanged.
- 2026-12-08: point 1's "Older readers" says that the site project writes
  `backup` only where the release it pins reads it, and "What the site
  delivers" 4 that the query for the object refuses where the pinned release
  does not. Neither is met as written: the pin is a tag, a digest and a url,
  and a release states no list of the members it reads. What holds: the site
  project names the pinned release in a finding while a person has
  `mac_backup`, an administrator answers it from the release's commit, and
  `person enrol` refuses a request without `backup_key` where the bundle had
  `backup`:
  [`a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup`](a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup.md),
  accepted 2026-12-08. The decision is unchanged.
- 2026-12-18: the hand check `mac_account_quota_holds` says that the quota is
  "the one the site states, as the provider reports it", and the hand script
  asked the person to look it up at the provider. That is no check a Mac's
  session can make, and at a storage box there is no quota per account to look
  up. What holds: at a host of the site's own the site's probe shows each
  person's account with its quota within the hour, and that is the evidence; at a
  storage box there is nothing to hold. The property leaves the Mac's session at
  both kinds, and the script needs no provider kind, which the bundle does not
  carry:
  [`a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it`](a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it.md),
  accepted 2026-12-18, point 2 (option K2). The decision is unchanged.
