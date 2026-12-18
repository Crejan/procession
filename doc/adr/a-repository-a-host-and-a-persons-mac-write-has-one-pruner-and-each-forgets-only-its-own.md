---
id: a-repository-a-host-and-a-persons-mac-write-has-one-pruner-and-each-forgets-only-its-own
title: A repository a host and a person's Mac both write has one pruner, the host's, and each writer forgets only the snapshots of its own host
date: 2026-12-18
status: proposed
---

# A repository a host and a person's Mac both write has one pruner, the host's, and each writer forgets only the snapshots of its own host

Sources are `path:line` on procession `agent/main` at `f0712be`, fundament
`agent/main` at `c5159a6f` and the crate `rustic_core` 0.14.0 that
`Cargo.lock` pins; a path of fundament is named with its project first.
Nothing was built or run for this record, and nothing here was seen on a Mac
or at a provider.

## Context

A site's operator decided that one restic repository at the provider's box is
written by two programs on purpose: a host's backup and the operator's Mac,
whose password reads the host's snapshots, which is wanted. The rule of a
migration stands: **a repository has one program that prunes**
(`crates/p-reserve/SPEC.md:1441-1447`). Today two programs prune such a
repository: the Mac's program Atticus forgets only snapshots of its own tag
and then prunes the whole repository, and the host's backup kit prunes it
daily once the host's next converge has run.

What is built and does not fit a shared repository:

- **preserve's prune forgets in every group of the repository.** It reads all
  snapshots and groups them by host and path
  (`crates/p-reserve-core/src/rustic.rs:466-469`), applies the one retention
  to every group, deletes what it does not keep and then repacks
  (`:490-504`). On a Mac in a shared repository it would thin the host's
  snapshots by the Mac's retention and be a second pruner. The SPEC says a
  Mac prunes its own repository (`crates/p-reserve/SPEC.md:788-789`), and the
  takeover record applies the Mac's retention "to every group of the
  repository, Atticus's included"
  (`crates/p-reserve/adr/on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key.md:208-214`).
- **The host kit's prune forgets in every group too.** It runs `restic forget
  --keep-... --prune` with no `--host` and no `--tag`
  (fundament `python/host/src/fundament_host/restic.py:173-183`, called from
  `python/host/src/fundament_host/backup_engines/restic_engine.py:348-366`).
  restic groups by host and paths by default, so the host's policy thins the
  Mac's snapshots as soon as the host prunes.
- **rustic takes no restic lock**, and `restic prune` beside a rustic backup
  is unsafe: restic deletes at once and relies on a lock rustic never takes
  (`crates/p-reserve/SPEC.md:1437-1440`, `:1448-1452`). `rustic_core` 0.14.0
  has no lock code; its prune marks unreferenced and unindexed packs and
  deletes them only at a later prune, after `keep_marked` (23 hours by
  default, `rustic_core` `src/commands/prune.rs:142`, `:1099-1113`), and
  preserve keeps that default (`crates/p-reserve-core/src/rustic.rs:496-497`).
  fundament's load refuses a repository whose entries mix preserve and the
  kit for that reason (fundament `doc/storage.md:348-352`,
  `tests/model/test_model_storage.py:198-201`); a person's Mac is no entry,
  so the refusal does not see it (fundament `doc/model/storage.md:312-319`:
  no repository row is made for a person).

### The operator's words, and the reading taken

"Exactly one program prunes that repository (today Atticus prunes it after
forgetting only its own tag)." Two readings:

1. *Prune* is repacking and deleting data; forgetting (deleting a snapshot
   file) is each writer's own, by its own policy, limited to its own
   snapshots.
2. *Prune* includes forgetting: one program forgets every writer's
   snapshots, each by a policy the pruner holds for it.

**This record takes reading 1.** The operator's own example separates the two
("forgetting only its own tag", then "prunes"), each writer keeps the
retention it already has, and a forget only deletes snapshot files, which is
safe beside any prune or backup of either engine. Reading 2 would put the
Mac's retention into the host's configuration.

## Decision

### 1. Who forgets: each writer, only its own host's snapshots, everywhere

- **preserve's prune forgets only snapshots whose host is the host its own
  backups record**, on Linux and on a Mac: the name `rustic_core` records for
  a backup (`SnapshotOptions::default()`, as adopt already finds the parent,
  `crates/p-reserve-core/src/rustic.rs:894-902`). Snapshots of other hosts
  are neither forgotten nor counted as kept; the dry run lists them per host
  as "another host's, not this program's". This holds in a repository with
  one writer too: there it changes nothing, except that a group recorded
  under an older name of the same machine is no longer thinned, which only
  keeps more.
- **The host kit's forget does the same**: `restic forget --host <the name
  restic records on this host>` (fundament's piece, below). With a filter
  restic still groups by host and paths within it.

### 2. Who prunes: the host, one program

- **The host prunes the shared repository**: it is always on, the
  repository is its, and its prune already runs daily. Before the host's
  switch to preserve (fundament's F4) that is the kit's `forget --host
  --prune`; after it, `preserve prune`, which removes with a delay of a day.
- **A Mac in a shared repository never prunes.** It forgets its own host's
  snapshots by its retention (the site's from the bundle, else the file's,
  else the preset Standard), and stops there: no `prune_plan`, no repack, no
  deletion of a pack. The daemon's prune job does the same, under its name
  (`forget` in the record, so that a reader sees nothing was repacked).
- **What tells a Mac that its repository is shared** is the site, through
  the bundle: a member `shared: true` of the `backup` object (fundament
  writes it, pledge reads it and hands it to preserve with the target over
  XPC, `doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md`). Left out,
  the Mac prunes as today. pledge refuses a member it does not know
  (`crates/p-ledge/src/backup.rs:193`), so a site writes it only where its
  pinned pledge reads it, as for `backup` itself
  (`doc/adr/a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup.md`).
- **Atticus stops pruning** the day the host's prune starts: its prune is
  switched off in its settings, its backups go on, and its forget of its own
  tag may stay where Atticus can keep it without pruning. From the host's
  switch to preserve on, a prune of Atticus is no longer only a second
  pruner but unsafe (restic deletes at once beside the host's rustic
  backup), so it must be off by then whatever else holds. At the Mac's
  switch Atticus's key is deleted (the takeover record, point 5, and the
  record on the switch in a shared repository).

The pruner at each stage:

| Stage | Writers | Forgets | Prunes | What stops the other |
|---|---|---|---|---|
| Today, before the host's prune runs | host (kit), Mac (Atticus) | Atticus: its tag | Atticus | the host's prune is not yet converged |
| The host's prune starts | host (kit), Mac (Atticus) | kit: `--host`; Atticus: its tag or nothing | the kit | Atticus's prune switched off in its settings, the same day |
| The host's switch to preserve | host (preserve), Mac (Atticus) | preserve: own host; Atticus: as before | preserve on the host | as before; now required for safety |
| The Mac's switch | host (preserve), Mac (preserve) | each: own host | preserve on the host | Atticus's key deleted; the Mac's bundle says `shared` |

### 3. Locks between two writers and one pruner

- **Today and until the host's switch** both writers are restic and honour
  restic's locks. A host backup or prune that meets the Mac's lock fails
  that run as `locked` and the next run tries again (the host's freshness
  alerts carry a missed day). A Mac that sleeps mid-backup leaves a lock that
  restic counts stale after 30 minutes; the kit's `restic unlock` before its
  prune removes stale locks (fundament
  `python/host/src/fundament_host/backup_engines/restic_engine.py:355-356`).
  A restic from 0.16 on that wakes after that notices its lock was not kept
  and ends without a snapshot; an older one may write a snapshot over packs
  the prune removed. Which restic Atticus runs is not known (adopt's
  `program_version` answers it).
- **A Mac on preserve beside the kit's prune is unsafe** and is not allowed:
  the Mac takes no restic lock, can be awake at the host's prune, and restic
  would delete packs the Mac's running backup uploaded or relies on. So the
  Mac's switch comes **after** the host's switch to preserve. fundament's
  load holds that order (point 4).
- **After both switches** the host's preserve prune runs beside a Mac's
  preserve backup: rustic only marks what no snapshot or index uses and
  deletes it a day later at the earliest, so a backup that has not written
  its index yet keeps its packs unless it runs longer than that delay. A
  Mac's forget beside the host's prune deletes only snapshot files of the
  Mac's host; a prune that has read the snapshots already keeps a little
  more for one round. No lock, no `unlock` and no stale state is involved.
- **Two pruners never meet** at any stage of the table, so no exclusive lock
  of one pruner can block the other.

### 4. What the site states (fundament's model, proposed to fundament)

- A person's row says that the Mac writes into a host repository of the
  site: `mac_backup: {account, key, repository: <the repository's name>}`,
  at the provider that states `person_backups` and holds that repository.
  `path` then names the same repository as seen from the person's account
  (the account's directory is the provider's and is not in the model; it is
  the operator's hand step to make it so).
- The bundle's `backup` then carries `shared: true`.
- The load refuses: a `repository` that is not a repository of that
  provider; one whose entries are not all on engine preserve (the property
  `one_program_writes_and_prunes_a_repository`: a Mac on preserve is a
  preserve writer, and restic's prune beside it is unsafe); one that no
  entry prunes (nothing would remove what the Mac forgets).
- Until the host's switch the row states no `repository`: the Mac's preserve
  then holds no key of the repository (its password answers
  `wrong-password`, `crates/p-reserve-core/src/rustic.rs:840-842`) and writes
  nothing, and the switch script stops where it finds another host's
  snapshots and the bundle does not say `shared` (the record on the switch).

### 5. Security

What is protected: the host's history and the Mac's history in one
repository. From whom: a second pruner by mistake (Atticus's schedule, a
Mac's preserve), and a Mac or its bound key that is taken over. The path: the
Mac's account at the provider, over SFTP, into the directory that holds the
host's repository; the boundary is between a person's device and the site's
host backups. What it leaves open: the Mac's account can write and delete
there, so a taken-over Mac can delete the host's repository; what stands
against that is the provider's snapshot plan, as for a Mac's own repository
(`crates/p-reserve/SPEC.md:788-789`). The Mac's password reads the host's
data, which the operator wants.

### Whose decision

The reading of the operator's words and the host as pruner work out the
operator's decision of 2026-12-18 and the rule of one pruner: the mayor's.
That a taken-over Mac can delete the host's repository follows from the
operator's choice of a shared repository and an account in its directory:
named here, not asked again.

### Checks proposed as durable

- `shared_mac_never_prunes`: a Mac whose target says `shared` forgets only
  its own host's snapshots and leaves every pack in place (procession).
- `prune_forgets_only_its_own_hosts_snapshots`: preserve's prune on a
  repository with snapshots of two hosts leaves the other host's untouched
  (procession), and the kit's the same (fundament).

## Consequences

- A host's retention no longer reaches a Mac's snapshots, and a Mac's never
  reaches the host's.
- A Mac whose name changed keeps the groups of its older names unthinned.
- The Mac's switch waits for the host's switch to preserve.
- pledge, preserve and fundament each gain one member or filter; the bundle
  member reaches a Mac only through a setup with a pledge that reads it.
