---
id: on-a-mac-preserve-backs-up-only-to-the-sites-target
title: On a Mac preserve backs up only to the site's target, taken from pledge before each use; a target in its configuration is refused there
date: 2026-12-07
status: accepted
---

# On a Mac preserve backs up only to the site's target, taken from pledge before each use; a target in its configuration is refused there

Accepted on 2026-12-07 by the mayor, option A, as working out requirement 8
of
[`mac-apps-from-atticus-behind-the-sockets`](../../../doc/adr/mac-apps-from-atticus-behind-the-sockets.md)
and point 5 of
[`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md)
within the mayor's bound of 2026-12-06. Entered on acceptance: the socket
record's `## Corrections` (its point 5.4 holds on Linux only),
`crates/p-reserve/SPEC.md` on a target, the backup target record's
`## Corrections` on the password file of setup step 6, and the socket page
on `targets`.

Sources are `path:line` on procession `agent/main` at `268559a` with the
changes of the commit that adds this draft. Nothing was
built or run. Each point says whether it **works out** an accepted record or
the SPEC (with the place) or is **new**.

## Context

preserve's configuration is a file of the person on a workstation: owned by
root or the running user, no group or other write bit
(`crates/p-reserve/SPEC.md:180-185`), and a `[[target]]` in it names a
`repository` that may be a local path (`:248-249`). Any program of the person
can write that file.

On a Mac preserve carries Full Disk Access, and macOS judges preserve started
by its launch agent as itself
(`crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md`, point 11). A
target a program wrote would make preserve copy what Full Disk Access shields
to a place that program chose. Point 5 of
[`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md)
closed the socket for that ("a new or changed target" widens; a target comes
from pledge, never from the peer) and left the file open (its point 5.4 and
Consequences). Requirement 8 of
[`mac-apps-from-atticus-behind-the-sockets`](../../../doc/adr/mac-apps-from-atticus-behind-the-sockets.md)
asks a check of its own for what widens. The mayor's bound of 2026-12-06: a
target a program of the person wrote must not make preserve send the
person's data to it without the person's yes, or must not be possible at
all; a file alone is not enough, because the file redirects what a
privileged program does.

The same holds for a file preserve is pointed at: a program of the person
can start preserve with another configuration, another `HOME`, or by a launch
agent of its own in `~/Library/LaunchAgents`, which macOS also judges as
preserve. A rule that rests on which file preserve reads does not hold.

## Decision

### The options

| Option | What it protects | What it costs |
|---|---|---|
| A. On a Mac only the site's target; no target from any file | Full Disk Access goes to no place a program of the person names, whatever file preserve reads and whoever starts it; nothing to store | a Mac without a site's `backup`, or a second target (an external disk), gets no backup by preserve |
| B. A target from the file counts only after the person's yes for its exact values | the same, and keeps the person's own targets | the yes must be kept where no program of the person writes: on a Mac the data protection keychain under preserve's own access group, which needs preserve in an app-like bundle with a provisioning profile (a second restructuring like the holder's, `crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md`), or the root helper, whose record forbids a value from the peer ("What the helper never does") |
| C. The configuration out of the person's reach (root's) | a written file | does not hold against another configuration path or `HOME` given at start; every exclude or schedule change needs an administrator; the daemon, which runs as the person, cannot write its own nouns |

### The choice

Option A. *Works out* point 5 of `what-widens-on-preserves-socket` and
requirement 8, within the mayor's bound; the choice among the three is *new*.

1. **No target from the configuration on macOS.** A `[[target]]` in
   preserve's configuration on macOS is refused at load, as an unknown key
   is (`crates/p-reserve/SPEC.md:180-184`), with the rule named: on a Mac a
   target comes from the site. *New.*
2. **One target, the site's.** On macOS preserve has one target, named
   `site`. Every verb that opens a repository (`run`, `reprovision`,
   `prune`, `check`, `verify`, `snapshots`, `ls`, `restore`), in the daemon
   and on the command line alike, takes its values from pledge's
   `backup.target` just before it opens the repository, and keeps no copy
   (works out point 5.2 of `what-widens-on-preserves-socket`, there for the
   daemon). Without pledge's answer the verb ends `failed` with pledge's code
   as the cause, `no-backup` where pledge keeps none.
3. **Nothing of the site's target comes from a file.** Its password file is
   preserve's own path in its state directory, written by setup step 6 of
   [`a-mac-gets-its-backup-target-from-the-site-bundle`](../../../doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md),
   not a member of the configuration; it has no `options`. *New.*
4. **What the configuration still says on macOS:** the sources and their
   excludes, the pairs to `site`, the schedule and the retention. None sends
   a byte to a place a program chooses: point 1 of
   `what-widens-on-preserves-socket` judged each (an exclude, the schedule,
   the retention only narrow, or copy more to the same target). *Works out*
   that table.
5. **Linux** is unchanged: there every program of the person can do what
   preserve does (`preserve-serves-only-its-own-uid`, its correction of
   2026-12-06).

### Hand check on a Mac

By the operator, on the commit it is run on, recorded with property, date,
commit, macOS version and result; with the hand script of preserve's first
backup and restore.

- `mac_configuration_names_no_target`: a configuration with a `[[target]]`
  whose repository is a local directory; preserve started by its launch
  agent and in Terminal refuses it at load and writes nothing there; the
  same configuration without that table backs up to the site's target.

### Pieces to build

One piece in preserve, after `target.from-site`: the refusal at load on
macOS, the target `site` with its values from pledge for every verb, the
password file's fixed path; tested on Linux against a model of pledge's
answer, with the platform as a parameter.

## Consequences

- A Mac backs up only to the site's target. A Mac without a site's
  `backup`, or a second target, has no backup by preserve; it says
  `no-backup`.
- On acceptance, `what-widens-on-preserves-socket` needs under
  `## Corrections`: its point 5.4 ("Targets the person writes stay in
  preserve's configuration") holds on Linux only; on a Mac see this record.
  `crates/p-reserve/SPEC.md:248-249` gains the same sentence.
- A target the person adds on a Mac (option B) needs the store named there;
  whether the product wants it is the operator's direction. Nothing waits on
  it: the operator's direction of 2026-12-06 names preserve for the backups
  of the Macs of dai, which have the site's target.
- A program of the person can still break or delete the configuration, so
  that backups stop; `health` reports the pair as it ages. That only takes
  away.

## Corrections

- 2026-12-07: point 4 ("None sends a byte to a place a program chooses") is
  wrong for a source with `[source.dump]`: its `scratch` and `staging` receive
  a restored dump in `verify` and `reprovision`, and its commands run as
  preserve (`crates/p-reserve/SPEC.md:620-679`). What follows on a Mac is the
  draft
  [`on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`](on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask.md),
  proposed. The decision is unchanged.
- 2026-12-07: point 2 takes the target "from pledge's `backup.target`", which
  was asked on `control.sock`, where nothing told preserve that pledge
  answered. It is asked over pledge's Mach service
  `de.c-it-work.procession.pledge.target`, with the requirement on pledge:
  [`preserve-asks-pledge-for-its-target-over-xpc`](../../../doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md),
  accepted 2026-12-07. The decision is unchanged.
