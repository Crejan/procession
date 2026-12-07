---
id: on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask
title: On a Mac preserve refuses a dump source at load, and check and verify ask the person's yes as ls does
date: 2026-12-07
status: accepted
---

# On a Mac preserve refuses a dump source at load, and check and verify ask the person's yes as ls does

Accepted: decided by the mayor, 2026-12-07, option a (A below), with `verify`
and `check` asking on macOS, as working out requirement 8 and point 3 of
[`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md).

Sources are `path:line` on procession `agent/main` at `70ca9af`. Nothing was
built or run on a Mac. Each point says whether it **works out** an accepted
record or the SPEC (with the place) or is **new**.

## Context

Point 3 of
[`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md)
puts reading a repository's contents on a Mac behind the person's yes, on the
socket and on the command line, "so that a program that starts the signed
preserve does not get past it" (`doc/adr/what-widens-on-preserves-socket.md:147-150`).
Its list is `ls`, `stat`, `find`, `read`, `restore` (`:123-124`); on the
command line `ls` and `restore` (`:147`). Requirement 8 asks a check of its
own for what widens (`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:55-56`),
and a rule that rests on which file preserve reads does not hold, since a
program of the person can start preserve with a configuration of its own
(`crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md:50-53`).

Three verbs outside that list hand a repository's contents, or preserve's
grants, to what the configuration names:

1. **A dump source.** `[source.dump]` names commands and paths
   (`crates/p-reserve/SPEC.md:576-586`). `verify` restores the newest dump into
   `scratch` and runs `verify` on it (`:668-679`); `reprovision` with a fresh
   guard restores `latest` into `staging` and runs `stop` and `load` (`:637-656`);
   `run` runs `command` (`:620-631`). Every command runs "as the user preserve
   runs as" (`:631`), in preserve's environment (`:653`, `:675`). The paths
   and commands come from the configuration, a file of the person on a
   workstation (`:183-188`), and `--config` names any file. So a program of
   the person gets a dump's contents in `scratch` or `staging` without a yes
   (limit: a snapshot tagged with that source's name, `:650`). And macOS judges
   preserve started by its launch agent as itself
   (`crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md:170-173`);
   whether a program preserve starts is judged as preserve too is macOS's rule
   of the responsible process, not measured here. If it is, a command of a
   dump source runs with preserve's Full Disk Access, whatever it does with
   it, and no question on the repository's contents closes that.
2. **`verify` of a tree** reads one file of the latest snapshot back and
   prints its path and size, in text and in JSON
   (`crates/p-reserve/SPEC.md:485-496`; `crates/p-reserve/src/maintain.rs:446-450`,
   `:474-478`). That is one name a run from the repository, which on a Mac
   holds what Full Disk Access shields: what `ls` shows, one at a time.
3. **`check`** in text output writes the engine's findings to stderr
   (`crates/p-reserve/SPEC.md:479-484`; `crates/p-reserve/src/maintain.rs:308-310`).
   rustic_core 0.14.0 names a file or a directory of a snapshot in its tree
   findings (`src/commands/check.rs:628-675` of that crate: a file without
   content, a blob missing from the index, a directory without a subtree).
   So a damaged repository shows names. Whether a program of the person can
   make a sound repository look damaged (through the engine's local cache,
   which preserve does not turn off: no `cache` in
   `crates/p-reserve-core/src/rustic.rs`) is not measured.

What the other verbs print, read from the code: `prune` the target, the ids it
forgot or would forget, how many it kept and the bytes no snapshot uses
(`crates/p-reserve/src/maintain.rs:227-260`); `snapshots` ids, times, the
configured paths and tags, judged not to widen
(`doc/adr/what-widens-on-preserves-socket.md:83`). Neither shows a name or a
byte of a snapshot. `run` stores and prints counts and the snapshot; what its
stderr says of a source file it could not read was not read here.

None of this is reachable on a Mac today: the darwin archive is built without
the engine (`crates/p-reserve/SPEC.md:239-240`), and `run` opens the
repository before it dumps (`:627-628`). It is reachable from the build that
gives the Mac its engine.

## Decision

### The options for a dump source

| Option | What it protects | What it costs |
|---|---|---|
| A. On macOS `[source.dump]` is refused at load | no command from a file runs under preserve's grants; no restored dump goes to a path a file names; holds whatever file preserve reads and whoever starts it | a Mac has no dump source. Nothing decided needs one: a dump source is the host contract with fundament (`crates/p-reserve/SPEC.md:548-556`), and a Mac's source is an APFS snapshot (`:350`) |
| B. `verify` and `reprovision` of a dump source ask the yes on macOS | the restored contents, for the person's yes | the commands still run under preserve's grants (Context, 1), in `run` too, where no restore happens; a `reprovision` at a Mac's setup asks |
| C. Accepted as it is | nothing | a program of the person reads every dump of the site's repository; against requirement 8, which the owner accepted, so the owner's to choose, not the mayor's |

### The choice

1. **Option A.** On macOS a `[source.dump]` in preserve's configuration is
   refused at load, as an unknown key is (`crates/p-reserve/SPEC.md:183-188`),
   with the rule named: on a Mac a source is a snapshot. In every build, with
   or without the engine. *Works out* requirement 8 and point 3 of
   `what-widens-on-preserves-socket` with the reasoning of
   `on-a-mac-preserve-backs-up-only-to-the-sites-target` (`:50-53`, a rule on
   which file preserve reads does not hold; its option A, where refusing loses
   nothing decided); the choice is *new*.
2. **`verify` and `check` ask on macOS.** On macOS `preserve verify` and
   `preserve check` ask the same yes as `preserve ls` before they open a
   repository (`doc/adr/what-widens-on-preserves-socket.md:121-150`, its
   point 3, same prompt, same 30 minutes for the daemon's connection; on the
   command line one yes per run). Without the yes they end `refused` and open
   nothing. A check or a restore test the daemon runs by itself, after a
   scheduled backup, asks nothing: no peer asks for it, and what it gives
   (its job record, the ledger, `health`, the daemon's log) is the result,
   counts and a cause from a fixed list of words, never a finding's text, a
   path or a byte of a file. That condition is what lets it go without the
   question; *works out* point 3. The alternative, to
   drop the names from their output on macOS, needs a list of the engine's
   finding texts that changes with each engine version, and leaves `check`
   without what it is for on a damaged repository. *New*; works out point 3.
3. **On the socket** `check` and `verify` are not offered
   (`crates/p-reserve/SPEC.md:397-398`); when they are, they join point 3's
   list on macOS. *Works out* point 3.1.
4. **`prune`, `snapshots`, `run` and `reprovision`** of a snapshot source ask
   nothing: they show no name or byte of a snapshot (Context). *Works out*
   point 1 of `what-widens-on-preserves-socket`.
5. **Linux** is unchanged (`doc/adr/what-widens-on-preserves-socket.md:151-153`).

### What only a Mac can show

No hand run is asked for this. For the one session at the second release
candidate, on a Mac, each recorded with property, date, commit, macOS version
and result:

- `mac_configuration_names_no_dump_source`: preserve started by its launch
  agent with a configuration that holds a `[source.dump]` refuses it at load,
  and the dump's command does not run (a command that writes a file, and no
  file after).
- `check_and_verify_ask_on_a_mac`: `preserve check site` and
  `preserve verify` started by another program ask the yes before they open
  the repository; without it they end `refused`.

The refusal at load and the order (the yes before the repository is opened)
are tested on Linux with the platform as a parameter. Whether a child of
preserve is judged by macOS as preserve is not needed once option A holds.

### Pieces to build

One piece in preserve, with the refusal of `[[target]]` on macOS
(`on-a-mac-preserve-backs-up-only-to-the-sites-target`, its piece): the
refusal of `[source.dump]` at load on macOS; `verify` and `check` behind the
prompt seam of point 3 on macOS, after that seam is built.

## Consequences

- A Mac backs up its snapshot source only; a database on a Mac is backed up
  as files of that snapshot or not at all by preserve.
- On a Mac `check` and `verify` cost the person one Touch ID a run.
- Entered on acceptance: `crates/p-reserve/SPEC.md` under `[source.dump]` (on
  macOS refused at load) and under "Keeping a repository in order" (on macOS
  `check` and `verify` ask).
- Corrections entered with this draft, because the statements are wrong
  whichever option is chosen: `what-widens-on-preserves-socket`, its row for
  `check` and `verify`; `on-a-mac-preserve-backs-up-only-to-the-sites-target`,
  its point 4.
