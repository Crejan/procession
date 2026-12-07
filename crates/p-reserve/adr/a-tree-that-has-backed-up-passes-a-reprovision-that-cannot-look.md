---
id: a-tree-that-has-backed-up-passes-a-reprovision-that-cannot-look
title: A tree pair with a success in the ledger passes a reprovision whose repository cannot be looked at; a pair without one fails it
date: 2026-12-07
status: accepted
---

# A tree pair with a success in the ledger passes a reprovision whose repository cannot be looked at; a pair without one fails it

Accepted: decided by the mayor, 2026-12-07, option C, as working out the
mayor's rule for a guarded dump.

Sources are `path:line` on procession `agent/main` at `8be3a86`.

## Context

`preserve reprovision <target>` makes a repository only where it is proven
absent; a location that cannot be looked at (an unreachable server, a refused
host key or key, a directory that cannot be read) is `failed`, exit 3, and
nothing is made (`crates/p-reserve/SPEC.md:331-343`). For a dump source the
mayor decided on 2026-12-07: an instance whose guard is there passes such a
target with exit 0, `repository` `unknown` and nothing changed, so that a
provider outage does not stop the converge of a running service; a fresh
instance still fails (`crates/p-reserve/SPEC.md:638-640`). As built it passes
only where the target has a dump source and every one of them has its guard;
"a target of trees alone fails as before" (`crates/p-reserve/SPEC.md:648-653`).

fundament's role is to run `preserve reprovision <target> --format json` for
every entry at every converge (`crates/p-reserve/SPEC.md:551-555`; piece F3 of
`doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`). A tree entry,
for example dai's booking, has no guard. So as the SPEC stands, a provider
outage stops the converge of an established host whose only backup is a tree,
and with it every other change to that host until the provider answers.

Today a tree entry gets no reprovision at all: the kit's refuses an entry
without a dump (fundament `python/host/src/fundament_host/backup_engines/reprovision.py:100-103`),
the role loops only over service entries (fundament
`python/model/src/fundament_model/bindings.py:2429-2430`,
`collections/ansible_collections/fundament/storage/roles/backup/tasks/main.yml:90-95`),
and nothing else initialises a tree's repository (`doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`, section 4).
So there is no rule of the kit to keep, and the role's call for a tree is new.

What reprovision does for a tree is only to make the repository. It never
writes over a tree and, on a location it cannot look at, never writes to the
repository. Whatever it answers there, no data is at risk; what is at stake is
whether a host goes live without a repository. `run` never initialises
(`crates/p-reserve/SPEC.md:320-323`), so a repository a converge did not make
stays unmade until the next converge, and the record that brought preserve to
the hosts holds that no window without a backup is opened (its Consequences).

### Options

Each option gives the case a host with tree pairs only, on a target that cannot
be looked at.

**A. Fail always (as built).** Exit 3, the cause on stderr.
Protects: a host never converges without a repository, whatever its history.
Costs: an outage at the provider stops the converge of every established host
with a tree entry, unrelated changes included (a security fix waits on
rsync.net). It treats the same unknown state differently for a tree and for a
guarded dump, with no reason in what reprovision does for either.

**B. Pass always.** Exit 0, `repository` `unknown`, the cause on stderr.
Protects: no converge stops on an outage.
Costs: a fresh host converges green without its repository. Its first `run`
fails, the pair is pending for `first_run_grace` (one hour) and then critical
(`crates/p-reserve/SPEC.md:171-179`), and the repository is made only at the
next converge someone starts. That is the window without a backup the record
rules out, opened silently.

**C. The ledger's last success stands in for the guard.** A tree pair is
established where the ledger the verb uses holds a last success for it (an
`ok` or an `incomplete` run: a snapshot was stored, so the repository was
there). A target that cannot be looked at passes, exit 0, `repository`
`unknown`, where every declared pair of it is established: a dump source by its
guard, a tree pair by its last success. Otherwise it fails as now.
Protects: an established host converges through an outage; a host that never
backed up to the target fails, so no host goes live without its repository.
Costs: reprovision reads the ledger it already opens to close the books of an
interrupted job (`crates/p-reserve/SPEC.md:301-304`,
`crates/p-reserve/src/write.rs:161`), and no new file or key. A ledger that
lost its entries (a host rebuilt, a kit's ledger moved away at a switch,
section 7 of `doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md`) makes an established host fresh: it fails on an
outage until its first success, the safe direction. A host converged with its
repository made but not yet backed up (the hours before its first `run`) fails
on an outage too. It needs the host's file to name the ledger fundament's
units write (below).

**D. A mark of its own.** reprovision makes a file per target when it answers
`initialised` or `exists`, and a target with its mark passes.
Protects: as C, and also the hours between the first converge and the first
`run`.
Costs: a new path, either a key or a place under `marker_dir`, that fundament
must keep and retire with the entry; a second record of the same fact the
ledger holds; and a mark says the repository was seen, not that this host
stored anything in it.

## Decision

### Recommendation

The draft recommended C. It answers the question the guard answers for a dump ("has this host
something in that repository?") from the one record preserve already keeps of
it, adds no state, and every way it can be wrong ends in a failed converge, not
in a host without a backup. The hours before a first `run` that D would cover
are a fresh host's, and a fresh host failing its converge on an outage is
what the mayor's rule accepts for a dump.

### The rule

Option C.

- `reprovision` of a target that cannot be looked at passes, exit 0, with
  `repository` `unknown`, every dump `kept` with `seed` false, and nothing
  changed, where every declared pair of the target is established: a dump
  source by its guard, a tree pair by a last success in the ledger the verb
  uses (`--ledger`, else the file's `ledger`, else the default). Otherwise it
  fails, exit 3, as now. For a target with dump sources only this is the rule
  built today; a target with both now also needs each tree pair's success.
- stderr names the cause and, on a pass, that nothing was looked at or
  changed; on a failure, which pairs have no success.
- What else fails whatever the guards say still fails whatever the ledger
  says: a config lost beside surviving files, a directory that holds something
  else, a refused option or password file, an initialisation that failed
  (`crates/p-reserve/SPEC.md:648-653`).
- What the operator sees on an established host: the converge goes on; the
  outage itself shows where it does today, as the scheduled `run` fails, the
  pair keeps its last success and ages to `overdue` and then `stale`, and the
  backup alerts fire.

### For fundament's role (F3)

The role keeps reading the exit code as the units do: 0 goes on, nonzero fails
the converge, 75 a lock not had. Built to the SPEC as it stands, it needs two
things more:

- It calls `preserve reprovision <target> --config /etc/fundament/backup/<entry>.toml --format json`;
  the file is what names the target and the ledger.
- `repository` `unknown` with exit 0 is no change, and the role shows it as a
  warning naming the entry and the target, so that a converge during an outage
  says so. `changed` is `initialised`, or a dump `restored` or `bootstrapped`;
  a seed is a dump with `seed` true.

### Security

Protected: the repository's contents and the host's data, from being treated
as empty. Reached by the converge running reprovision as root against the
provider over SSH with the pinned `known_hosts`. A refused host key is "could
not tell": under C an established host passes its converge without sending
anything past the key check, and its `run` refuses the same key, so the pair
ages and alerts. The ledger becomes an input to this decision. It is written
by preserve as root in the textfile directory; whoever can write that file can
make a fresh host pass on an outage, which makes nothing and writes nothing
there. No option lets reprovision write over an unknown state.

## Consequences

- On acceptance the SPEC's sentence "a target of trees alone fails as before"
  (`crates/p-reserve/SPEC.md:650-652`) is replaced by the rule above, and
  reprovision reads the ledger's last successes of the target's pairs.
- The host's file names `ledger` (fundament renders it,
  fundament `python/model/src/fundament_model/backup_plan.py:419-422`); the
  example of `doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md` is corrected for it.
