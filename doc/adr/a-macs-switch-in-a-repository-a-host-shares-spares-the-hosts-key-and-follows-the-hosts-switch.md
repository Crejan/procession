---
id: a-macs-switch-in-a-repository-a-host-shares-spares-the-hosts-key-and-follows-the-hosts-switch
title: A Mac's switch in a repository a host shares spares the host's key, thins only the Mac's snapshots, and comes after the host's switch to preserve
date: 2026-12-18
status: proposed
---

# A Mac's switch in a repository a host shares spares the host's key, thins only the Mac's snapshots, and comes after the host's switch to preserve

Sources are `path:line` on procession `agent/main` at `f0712be`. Nothing was
built or run for this record, and nothing here was seen on a Mac or at a
provider. It works out the record
`doc/adr/a-repository-a-host-and-a-persons-mac-write-has-one-pruner-and-each-forgets-only-its-own.md`
(below: the pruner record) for the switch of
`crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md`
(below: the takeover record) and the hand session of
`doc/adr/a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it.md`.

## Context

The takeover record assumed that the Mac's repository is the Mac's alone
(`crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md:157-165`).
At the site in question the Mac's program Atticus writes into the host's
repository, and the operator wants it so. What is built then does three
things it must not do:

- **`adopt --retire` deletes the key the old password opened**
  (`crates/p-reserve-core/src/rustic.rs:778-781`, `:866-872`), with no
  knowledge of who else opens with it. Where the host and Atticus open one
  key file with one password, the host is locked out: its next backup ends
  `wrong-password` and stores nothing until it has a key again. Nothing of
  the data is lost, but the host's backup stops. Where they hold two key files
  with the same password, the old password opens whichever key file comes
  first, so adopt may delete the host's, and then ends `failed` because the
  old password still opens the repository (`:873-879`). Where they hold two
  key files with two passwords, only Atticus's goes, as intended. How many
  key files the repository holds is not known.
- **The dry run and the first prune thin every group.** The switch's step 5
  judges `preserve prune site --dry-run` per group of host and path
  (`crates/p-reserve/mac/hand-test/switch-run.sh:466-491`), and preserve's
  prune applies the Mac's retention to the host's groups too and repacks
  (`crates/p-reserve-core/src/rustic.rs:466-504`).
- **The first `preserve run` of the Mac takes no restic lock** while the host
  is still on the kit, whose `restic prune` beside it is unsafe
  (`crates/p-reserve/SPEC.md:1437-1440`).

## Decision

### 1. Order: the Mac's switch comes after the host's switch to preserve

The Mac switches only once the host's repository is written and pruned by
preserve (the pruner record, point 3). The bundle's `backup.shared` is what
says so on the Mac: fundament writes it only for a repository whose entries
are all preserve's (the pruner record, point 4).

Rejected: the Mac's preserve taking restic's lock, so that it could switch
while the host still runs the kit. It would protect the Mac's backups from
the kit's prune, but needs restic's lock files written, refreshed and read
by preserve (`rustic_core` 0.14.0 has none), and a Mac that sleeps would
leave a lock the host must judge stale. The host's switch is planned
anyway; waiting for it costs only time.

### 2. `adopt` in a shared repository

- **It refuses, before anything is written, a repository that holds
  snapshots of another host** where the target does not say `shared`: the
  person is about to take over a repository the site does not know as
  shared. The outcome is `failed`, the words name the other hosts and their
  counts, and nothing changed (the check runs after the old password opened
  the repository and before `add_key`).
- **`--spare <key id>`**: with `--retire`, the key the old password opened
  must not be this one, or adopt refuses before `add_key` and nothing
  changes. Where the target says `shared`, `--retire` without `--spare` is
  refused. adopt never deletes the spared key under any flag. An id is the
  key file's name, at least 8 hex digits as a prefix that names one key.
- **Its record lists each key** by id with the host, user and time its key
  file records, marks the one the old password opened and the one
  preserve's opens, and lists the snapshots' hosts with counts. No value of
  a key.
- **`preserve keys <target> [--format json]`**, a reading verb, on Linux and
  on a Mac: the same list for the key this program's password opens. On the
  host it gives the id the switch spares, from the host's own password file,
  so that nobody types or sees the host's password.

### 3. When the host and Atticus open one key

Then the old key cannot go without the host's backup going with it. Two
ways:

| Option | What it protects | What it costs | What it leaves open |
|---|---|---|---|
| A. Before the switch the host gets a key of its own: the operator makes a new password for the host, a key for it is added with the old one, the site's store holds the new one, a converge delivers it and the host's next run opens with it; then the Mac's switch spares that key and deletes the old | the one-pruner rule by the repository, as the takeover record decided; the host's backup goes on | a secret the operator makes and one converge; about 20 minutes of the operator | nothing beyond today |
| B. No `--retire`: Atticus's key stays and its schedule and prune are off by its settings | the switch without a new secret | the takeover record's own reason: one pruner then rests on Atticus's settings (`crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md:246-252`) | a later Atticus prune, which beside preserve's host backup is unsafe, not only a second pruner |

**Recommended: A.** B is the risk the takeover record left to the operator
and did not propose. Which case holds is the fact the switch needs first;
with two key files and two passwords neither is needed.

### 4. What changes in the switch script and the runbook

In `crates/p-reserve/mac/hand-test/switch-run.sh`, before the typed word:

- it reads the target's `shared` from preserve's status; where it is not
  there and adopt refuses for another host's snapshots, it stops and says
  that the site has not stated the shared repository, nothing changed;
- it asks for the host's key id, which the operator reads on the host with
  `preserve keys` (a step of the site's page, with its exact command), and
  passes it as `--spare`;
- the question about Atticus (`:359`) stays: its schedule and its prune are
  off, Atticus runs on; the check that no `restic` process runs on the Mac
  (`:366-374`) stays. The host's run needs no pause: adopt writes key files
  only, and the host's preserve takes no lock.

After the typed word:

- the dry run of step 5 lists the Mac's own groups to judge, and the other
  hosts' groups as kept, not this program's; the person judges only the
  Mac's;
- the first prune after the switch is the Mac's forget (the pruner record,
  point 2), which forgets of Atticus's snapshots what the retention does not
  keep where they carry the Mac's host name; those under another name stay;
- the record adds the spared key id and the hosts' counts; the hand check
  `adopted_repository_opens_only_for_preserve` gains a line: the host's next
  backup after the switch ends ok, read from the host's own freshness by the
  mayor, no time of the operator.

In `ci/hand-test/README.md`, "A Mac whose site backup is new"
(`ci/hand-test/README.md:222-363`): step 17 names this order (the host's
switch done, the site's row states `repository`, a new invitation and setup
with a pledge that reads `shared`) and the host's key id read before it.

### 5. The candidate at `f0712be` and the operator's hand session

Steps 1 to 14, 18 and 19 of the runbook can run on that candidate with the
switch held back: the session writes only to the test path beside the
site's path, reads the site's path once with preserve's own password, which
answers `wrong-password`, and preserve's daemon with the package installed
fails the same way and writes nothing
(`ci/hand-test/README.md:325-336`); step 19 prunes the test repository
only. Steps 15 to 17 wait for this record's pieces in a release, the host's
switch and the site's new statement. One rule for the time between: nobody
runs `preserve adopt` by hand on that candidate. After an adopt, even
without `--retire`, its daemon could open the shared repository and its
prune would thin the host's snapshots by the preset Standard and repack.

### Whose decision

The order and the refusals work out the operator's decision of 2026-12-18
and the takeover record: the mayor's. Option A of point 3 asks a new secret
of the operator and option B a risk the takeover record left to the
operator: where one key is shared, that is the operator's choice.

### Checks proposed as durable

- `adopt_never_deletes_the_spared_key`: with `--retire --spare` naming the
  key the old password opens, adopt changes nothing (procession).
- `adopt_refuses_a_repository_of_other_hosts_not_stated_shared` (procession).

## Consequences

- The Mac's switch waits for the host's switch, and for a new invitation and
  setup of the Mac with a pledge that reads `shared`.
- The host's backup cannot be locked out by the Mac's switch.
- Atticus's snapshots under another host name stay until the person removes
  them.
