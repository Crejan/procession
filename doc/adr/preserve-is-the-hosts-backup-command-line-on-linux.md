---
id: preserve-is-the-hosts-backup-command-line-on-linux
title: preserve is the hosts' backup command line on Linux, in place of restic and fundament's kit; fundament keeps the schedule, the units, sanoid, zfs_send and the collectors
date: 2026-12-07
status: accepted
---

# preserve is the hosts' backup command line on Linux, in place of restic and fundament's kit; fundament keeps the schedule, the units, sanoid, zfs_send and the collectors

The operator's direction of 2026-12-07: preserve on Linux as a command line
without a scheduler (the conventions, the configuration, the access layer
and the verbs fundament's jobs call); fundament's backup role installs it
instead of restic and the kit; the hosts of dai step one (chat and booking)
do not first go live on restic and the kit if preserve can carry them;
restic stays in the guest for the compatibility tests.

Accepted on 2026-12-07 by the mayor, as working out that direction, with
the cut given to the designer by the operator ("the designer's call"). The
open points as decided: (1) chat and booking take no first converge without
their backup: they wait for the bold set of section 8 (P1 to P6, F1 to F3,
D1); (2) the register: option R1; (3) one binary, same verbs: option A; (4)
the artifact is x86_64 against Debian 13's glibc, the install on a host
proves that the binary runs there (fundament's piece asserts it), and an
arm64 or musl build comes only when a host needs it; (5) the cut as section
4 has it. Entered on acceptance: `crates/p-reserve/SPEC.md`, the section
"On a host: the contract with fundament" and the places it changes.

Sources are `path:line` on procession `agent/main` at `ab02a59`, fundament
`agent/main` at `1fbe4a45`, dai at `30f44ac`, tum at `3aca79f` and
c-it-work at `664e3b8`; a path of another project is named with its project
first, and fundament's long prefixes are shortened: `role/` is
`collections/ansible_collections/fundament/storage/roles/backup/`, `kit/` is
`python/host/src/fundament_host/`, `plan` is
`python/model/src/fundament_model/backup_plan.py`. Nothing was built or run
for this record. Each point says whether it **works out** an accepted record or
the SPEC (with the place) or is **new**.

## Context

What exists on each side:

- **fundament.** The role installs the pinned restic 0.18.0 for amd64 and
  arm64 (fundament `role/defaults/main.yml:3-6`, `role/tasks/restic.yml`),
  the repository key and password files (`role/tasks/main.yml:17-39`), one
  pinned `known_hosts` (`:41-48`), links the kit's `fundament-backup`
  (`:50-55`), renders `/etc/fundament/backup.json` (`:58-64`), runs
  `fundament-backup reprovision` for every service entry before the service
  starts (`:78-83`), and hands the units to `monitored_job` (`:96-103`).
  The model renders the settings and the units in one place (fundament
  `plan:151-180`, `:268-310`).
- **preserve.** A host runs one-shot verbs from systemd timers and the CLI
  works fully without a daemon (decided, `crates/p-reserve/SPEC.md:679-680`).
  Built: `run` of tree sources, `reprovision` (initialise only when proven
  absent), `prune`, `check`, `verify`, `snapshots`, `ls`, `restore`, `health`
  (`crates/p-reserve/SPEC.md:272-408`). The SFTP backend with a pinned
  `known_hosts` is built in the library (`crates/p-reserve/SPEC.md:616-635`,
  `crates/p-reserve-core/src/rustic.rs:99`, `:366`) and no `[[target]]` names
  it: every verb opens a `Location` (`crates/p-reserve/src/repo.rs:199`,
  `crates/p-reserve/src/write.rs:284`), that is a local path, `opendal:sftp`
  or `rest:` (`crates/p-reserve/SPEC.md:249-250`), and OpenDAL's SFTP cannot
  be given a pinned file (`:609`). So today **no preserve verb on the
  command line reaches rsync.net or a Storage Box with the pinned host key.**
- The Linux release archive builds preserve **without its engine**
  (`ci/package/package.sh:102-103`, `doc/mvp-install.md:943`), for x86_64
  only (`ci/package/README.md:45-52`).

## Decision

### In short

Decided: preserve's one-shot verbs replace restic and the kit's restic engine
on the hosts; fundament renders one preserve file per entry and keeps the
units, sanoid, zfs_send, the quota probe and the collectors; the cut of
section 4 with register option R1; one binary (section 5, option A); the
archive with the engine, installed as `place` is (section 6); the pieces of
section 8, the bold set before dai step one's chat and booking take their
first backup.

### 1. The contract between fundament's jobs and preserve

Who calls the kit: `backup-<entry>.service` runs `fundament-backup run
<entry>` on the entry's `schedule` with `TimeoutStartSec` the entry's
`timeout`; `backup-<entry>-<verb>.service` runs `prune`, `check` and `verify`
where the entry declares them (fundament `plan:161-179`); each is a
oneshot with `fundament-job-metric` as `ExecStopPost`, and only systemd's
verdict counts (fundament
`collections/ansible_collections/fundament/linux/roles/monitored_job/README.md:13`).
The role runs `reprovision` at converge and reads the words `changed` and
`seed` from its stdout (fundament `role/tasks/main.yml:78-83`, `:107-115`,
`kit/backup_engines/reprovision.py:161-164`), and `snapshots` after a seed,
asserting non-empty output (fundament `role/tasks/seed.yml`). The rest is by
hand, named in the alerts' annotations (fundament
`collections/ansible_collections/fundament/observability/roles/prometheus/templates/rules/backup.yml.j2:19-20`)
and the sites' pages. Exit codes of every kit verb: 0, 1, and 75 for a lock
not had after its wait (fundament `kit/backup_engines/cli.py:177-179`,
`kit/locks.py:21`).

| Verb | The kit today | preserve at `ab02a59` | Difference |
|---|---|---|---|
| `run <entry>` | Under the repository lock (waits `lock_wait`, else 75), `restic unlock`, never initialises; per ZFS dataset the newest snapshot mounted read-only at `/mnt/restic-snap/<dataset>` under the group lock, tags `<dataset>` and `snap:<name>`; a tree read live, tag its path; a dump: refused without its guard file, written by the declared command (umask 077), tag the entry name, removed once stored; `.backup_excludes` in a source root; an upload limit inside a window of hours; a deadline per source; refused on a non-writer. Ledger after each source: three families, labels `source` (the dataset or path) and `target` (`restic:<repo>`). Exit 1 on any failure, restic's exit 3 (unreadable files) included (fundament `kit/backup_engines/restic_engine.py:133-345`, `kit/backup.py:22-24`, `kit/backup_engines/cli.py:150-156`) | `run` takes no entry: every declared pair of its configuration; tree sources only; tag the source's name; no lock, no deadline per pair, no exclude, no upload limit, no writer flag; ledger names are plain words `[a-z0-9][a-z0-9._-]{0,63}` and the textfile's prefix is configurable; exit 0, 1 for `incomplete`, 3 failed, 4 usage (`crates/p-reserve/SPEC.md:186-195`, `:281-302`, `:403-408`) | entry selection; dump and ZFS sources; lock and 75; target over SFTP; names and labels; `incomplete` counts for freshness in preserve (decided, `crates/p-reserve/SPEC.md:504-509`) and fails the unit in both |
| `prune <entry> [--dry-run]` | `forget --prune` by `keep` (`within`, `last`, `hourly` to `yearly`, `unlimited`), `max_repack`, under the repository lock (fundament `kit/backup_engines/restic_engine.py:348-366`) | `prune <target> [--dry-run]`: `keep_last` to `keep_yearly`, `keep_within_days`, a rule of 0 refused; deletion in two steps (`crates/p-reserve/SPEC.md:366-385`) | no `unlimited`, `within` only in whole days, no `max_repack`, no lock |
| `check <entry>` | `check --read-data-subset n/t`, the part moving by calendar month; writes four families `..._backup_check_*{backup,target}` that the rule `BackupCheckCompleted` reads (fundament `kit/backup_engines/restic_engine.py:369-393`, `kit/backup_engines/verify.py:76-108`) | `check <target>`, one of `read_groups` parts, moving every 30 days; no metric (`crates/p-reserve/SPEC.md:386-391`, `:406-407`) | the metric file; the rotation's clock (no consumer depends on which part) |
| `verify <entry> [--dry-run]` | ZFS: one file per dataset, datasets rotating by quarter, compared with the snapshot named by the `snap:` tag; a dump: the newest restored to scratch and the declared `list_command` run on it; a tree: refused. Appends one line to the restore-test register and runs its exporter (fundament `kit/backup_engines/restic_engine.py:396-521`, `kit/backup_engines/verify.py:206-243`) | `verify`, every pair: one file of the latest snapshot compared by SHA-256 with the live tree; 0 verified, 1 some skipped, 3 failed (`crates/p-reserve/SPEC.md:392-401`) | dump and ZFS verify; the register line; no `--dry-run`; preserve verifies a tree, the kit does not |
| `snapshots <entry>` | one line per snapshot, nothing when empty | `snapshots <target>` (`crates/p-reserve/SPEC.md:243-248`) | the seed's assertion reads the output: it must stay empty for an empty repository |
| `restore <entry> <snapshot> [<path>] --into <dir> [--hours]` | a new or empty directory, never inside a dataset the entry reads; a deadline | `restore <target> <snapshot> <path> --to <dest>`, absolute, absent or empty (`crates/p-reserve/SPEC.md:262-264`) | path required in preserve; the dataset check; the deadline; the pages name the kit's form |
| `reprovision <entry>` | service entries only: proven absent or empty bootstraps (guard touched), snapshots restore `latest` into staging, then the type's `stop` and `load`, then the guard; `restic init` when absent and the writer; prints `changed`, `seed` (fundament `kit/backup_engines/reprovision.py:100-165`) | `reprovision <target>`: initialises when proven absent, else `exists`; restoring a seed not built; JSON `repository` (`crates/p-reserve/SPEC.md:304-314`) | restore, `stop`, `load`, guard, `seed`; preserve's takes any target |
| `mount`, `unmount`, `unlock` | FUSE browse, by hand; restic's stale locks | not in v1, and `unlock` dropped while the engine takes no locks (`crates/p-reserve/SPEC.md:463-470`, `:591-595`) | `ls` and `restore` replace browsing; works out the SPEC |

### 2. The configuration

backup.json is a flat rendering private to the pipe from fundament's model
to its kit (fundament `plan:268-310`; the kit refuses a missing key, fundament
`kit/backup_engines/cli.py:144-149`). preserve's configuration is its contract
on every platform, read strictly (`crates/p-reserve/SPEC.md:181-186`).

**fundament renders preserve's file; preserve reads nothing of fundament's.**
*New.* Why: one format for preserve on a Mac and a host keeps one parser and
one set of rules about names and secrets; the model already has one renderer
(`plan`), which writes another shape; and a reader of backup.json in preserve
would carry fundament's keys (`zfs_command`, `sftp_list`, `group_lock`) into a
product whose SPEC names a configuration of its own. The keys preserve lacks
are needed in either case.

- **One file per entry**: `/etc/fundament/backup/<entry>.toml`, root, 0644
  (no secret in it, as backup.json today). The unit runs `preserve run
  --config <file> --ledger <textfile dir>/fundament_backup_<entry>.prom`, so
  "every pair of the file" is the entry, the ledger file keeps its name and
  the stale sweep its list (fundament `plan:313-320`). No entry argument is
  added to preserve.
- **Names**: the source's name is the entry's name for a dump, and a plain
  word fundament derives for a tree or a dataset; the target's name is the
  repository's. `metric_prefix = "fundament_"` keeps the three families'
  names. The labels change (`source` from a path to a name, `target` from
  `restic:<repo>` to `<repo>`); the alert rules are rendered from the same
  model, so they follow.
- **What the file gains** (pieces in section 8): `[target.sftp]`, a lock file
  and wait, `[source.dump]`, the restore-test register; later the ZFS source,
  excludes, the upload window, a deadline per pair and `writer`.

```toml
metric_prefix = "fundament_"
marker_dir = "/var/lib/fundament/preserve/chat"

[[source]]
name = "chat"
[source.dump]
command = ["fundament-zulip-dump"]
directory = true
path = "/var/lib/fundament/dumps/chat.dump"
guard = "/var/lib/fundament/restore/chat.initialized"
stop = ["fundament-zulip-guard"]
load = ["fundament-zulip-load"]
staging = "/var/lib/fundament/restore/chat.staging"
verify = ["pg_restore", "--list", "{path}/zulip-backup/database"]

[[target]]
name = "chat"
password_file = "/etc/fundament/backup/chat.password"
lock_file = "/run/backup-repo-chat.lock"
[target.sftp]
host = "<the provider's host>"
port = 22
user = "chat"
path = "chat"
known_hosts = "/etc/fundament/backup/known_hosts"
identity = "/etc/fundament/backup/chat.key"
[target.retention]
keep_last = 3
keep_daily = 7
keep_weekly = 5
keep_monthly = 12
keep_yearly = 3

[[pair]]
source = "chat"
target = "chat"
```

Commands are argument lists, never a shell line: fundament splits the
catalogue's strings when it renders.

### 3. The access layer

| What | The sites | fundament on the host | preserve |
|---|---|---|---|
| Repository form | SFTP only: rsync.net (dai `main/backups.yml:12-18`, tum `lab/backups.yml:16-19`), a Storage Box (c-it-work `home/backups.yml:7`); no local repository; a `zpool_class` is zfs_send's | `sftp:<login>@<host>:<path>` and an `ssh` command line (fundament `plan:218-232`) | `SftpBackend` (`crates/p-reserve-core/src/sftp.rs:49-67`): host, port, user, root, `known_hosts`, identity, `ssh` program, connect timeout; built, reached by no `[[target]]` |
| Host key | pinned lines per repository, from `backups.yml` | `/etc/fundament/backup/known_hosts`, root 0644 (fundament `role/tasks/main.yml:41-48`); `StrictHostKeyChecking=yes`, `BatchMode`, `IdentitiesOnly` (fundament `plan:213-215`) | the same options plus `-F /dev/null`, `GlobalKnownHostsFile=/dev/null`, `UpdateHostKeys=no`, nothing forwarded (`crates/p-reserve/SPEC.md:620-630`): stricter, nothing lost |
| Key | per repository | `/etc/fundament/backup/<repo>.key`, root 0400 (fundament `plan:198-200`, `role/tasks/main.yml:17-27`) | `identity`, a key file |
| Password | per repository | `/etc/fundament/backup/<repo>.password`, root 0400 (fundament `role/tasks/main.yml:29-39`) | `password_file`: regular, owned by root or the running user, no group or other permission (`crates/p-reserve/SPEC.md:259-262`); root 0400 passes |
| Who runs it | root, the units have no `User=` | root | root on a host; the configuration owned by root passes its owner check (`crates/p-reserve/SPEC.md:181-185`) |

The files, their owners and their delivery stay as they are; only the program
that reads them changes. *Works out* `crates/p-reserve/SPEC.md:482-483`.
Not verified: a relative `root` (`chat`, resolved against the account's home)
with `SftpBackend`; its tests ran against a local `sshd` only
(`crates/p-reserve/SPEC.md:650-651`).

### 4. The cut

The rule: **what touches a repository, or decides what a source is, goes into
preserve; what schedules, snapshots a pool, replicates pools, or watches a
provider stays in fundament.** *New*, within the operator's direction.

| What the kit does | Where | The seam |
|---|---|---|
| Service dumps: the command, the directory form, umask 077, a stale dump removed first, the guard file, removal once stored | **preserve**, a source kind (planned, `crates/p-reserve/SPEC.md:453-454`) | `[source.dump]`; the commands are the service type's (fundament `plan:248-257`) |
| Reprovision of a service: restore `latest` to staging, `stop`, `load`, guard; bootstrap only on proven absent or empty; `seed` | **preserve**, `reprovision` of a dump source | the role reads `preserve reprovision <target> --format json` (`initialised`, `exists`, `restored`, `bootstrapped`, `seed`) instead of words on stdout. "Could not tell is never empty" is a rule of the probe and must sit with it |
| Initialising a tree's repository | **preserve**, built | fundament calls `reprovision` for every restic entry; today `backup_reprovision` holds service entries only (fundament `python/model/src/fundament_model/bindings.py:2395`), and nothing else found initialises a tree's repository |
| Dump verify (`list_command`) | **preserve**, `verify` of a dump source | `[source.dump] verify` |
| The restore-test register line | **preserve** writes the line, option R1 below | `--register <file>`; the file, the exporter, the hand legs and the alert stay fundament's |
| Check result metrics | **preserve** (listed as not built, `crates/p-reserve/SPEC.md:406-407`) | `--metrics <file>`, the four families and labels the rule reads today |
| ZFS sources: newest snapshot, read-only mount at a fixed path, tags `<dataset>` and `snap:`, device id, per-dataset deadline, ZFS verify by quarter | **preserve**, the Linux snapshot seam (`crates/p-reserve/SPEC.md:516-518`) | `[source.zfs]`; the group lock is a file both preserve and zfs_send take (`flock`), its path rendered by fundament |
| `.backup_excludes`, the upload limit in a window of hours | **preserve** (`crates/p-reserve/SPEC.md:471-473`, `:406`) | keys of the source and the target |
| Locks and exit 75 | **preserve** | `lock_file` per target and `--lock-wait`; outcome `locked`, exit 75, the holder named |
| `writer` | **preserve** | `writer = false` refuses `run`, `prune` and `reprovision`'s writes |
| zfs_send (syncoid to rotating pools), its import, scrub and verify | **fundament**: a non-goal of preserve (`crates/p-reserve/SPEC.md:55-56`). The kit stays only for it: hosts with a `zpool_class` target keep `fundament-backup` with the zfs_send engine (fundament `kit/backup_engines/zfs_send.py:1-26`) | the group lock file |
| sanoid, the ZFS status collector | **fundament**, by the operator's word | none |
| The quota probe | **fundament**: it reads the provider's ZFS through a forced command on its own timer and touches no repository (fundament `role/tasks/zfs.yml:109-111`, `role/templates/offsite-quota-exporter.sh.j2`) | none |
| `mount`, `unmount`, `unlock` | **gone** on the hosts (works out `crates/p-reserve/SPEC.md:463-470`) | `ls` and `restore` |

Option R1 against R2 for the register: R1, preserve appends fundament's line
(`<date> | auto: <how> out of <target> | <n>s | ok|fail | <notes>`,
fundament `kit/backup_engines/verify.py:228-231`) to the file it is given:
no fundament change, the hand legs and the alert unchanged; preserve learns
one line format. R2, preserve publishes its own result family and fundament's
rule reads it beside the register: preserve stays free of the format;
fundament changes its exporter and rules and must merge two sources of one
freshness. Recommended and decided R1: one piece fewer, nothing in the alerts
moves.

Security of the cut. A dump, `stop`, `load` and `verify` command is run as the
user preserve runs as, from its configuration. On a host that is root, and
the file must be root's with no group or other write bit
(`crates/p-reserve/SPEC.md:181-185`): the same trust as backup.json and the
kit today, which run the same commands as root. On a Mac or a person's Linux
desktop the commands run as the person, who can run them anyway. Over the
socket, a `backup` job of a dump source runs that command too; the socket
serves only the daemon's own uid (`crates/p-reserve/adr/preserve-serves-only-its-own-uid.md`),
so nothing widens.

### 5. What preserve on Linux leaves out

The scheduler, the daemon and the socket are not used on a host: fundament
renders no `[schedule]`, installs no unit for `preserve serve`, and calls only
one-shot verbs. *Works out* `crates/p-reserve/SPEC.md:679-680`.

| Option | Protects | Costs |
|---|---|---|
| A. Same binary, same verbs; the host does not start `serve` | one artifact and one test set; the archive already carries `preserve` (`ci/package/package.sh:30`) | `preserve serve` can be started by root on a host; it serves root's uid only |
| B. A cargo feature that leaves `serve` out of the host build | no daemon code on a host | a second build and a second test set; cargo unifies features across the workspace, so a feature that removes is easy to get wrong |
| C. A second binary | the same as B | a second command line to keep in step with the first |

Recommended and decided A: the daemon does nothing unless started and then
serves only its own uid; what B and C protect is root starting a program it
could start anyway.

### 6. How fundament installs it

- **Shape**: fundament's precedent for a procession artifact is `place`:
  `{path|url, sha256}`, a URL fetched by the controller
  (fundament
  `collections/ansible_collections/fundament/workstation/roles/place/meta/argument_specs.yml:14`,
  `python/model/src/fundament_model/catalogue/service-types.yml:672-679`).
  preserve takes the same: the Linux archive per architecture, its SHA-256 from
  the release's `SHA256SUMS`, fetched by the controller and copied, unpacked
  to `/usr/local/lib/fundament-backup/preserve-<commit12>`, linked as
  `/usr/local/bin/preserve`; the installed build asserted by its digest. No
  host reaches GitHub. *Works out* the `place` precedent.
- **What the release must build that it does not**: preserve with
  `engine-rustic` (`ci/package/package.sh:102-103` builds it without;
  `doc/mvp-install.md:943`), named in `BUILD-INFO`; its build time grows by the
  engine's dependencies (`crates/p-reserve/SPEC.md:611`).
- **Architectures**: the release builds x86_64 Linux only
  (`ci/package/README.md:45-52`), and no check has built x86_64 Linux yet
  (`ci/package/README.md:58-61`). fundament pins restic for amd64 and arm64.
  dai step one's hosts are Verda VMs and a container on one; their
  architecture is not stated in dai's host files and was not verified. An
  arm64 Linux archive is a release piece only once a host needs it.
- **libc**: the archive links the glibc of Debian 13, 2.41
  (`doc/mvp-install.md:1101`). dai's chat and hub run Ubuntu 26.04 (dai
  `main/hosts/chat.yml:32`); that its glibc is at least 2.41 is not verified.
  A host on an older distribution cannot run it; a static (musl) build of
  preserve alone would remove that question and costs a second toolchain in
  the release image. Decided: x86_64 against Debian 13's glibc; fundament's
  install asserts on the host that the binary runs there, and an arm64 or musl
  build comes only when a host needs it.

### 7. Compatibility

Shown: the engine lists, reads and restores a local repository written by
restic 0.19.0 with matching SHA-256; opening takes no lock and changes
nothing; a `restic backup` holding its lock does not stop reading
(`crates/p-reserve/SPEC.md:614`, `:648-652`); the SFTP backend against a local
`sshd` (`:650-651`).

Not shown: preserve **writing** (`run`, `prune`) into a repository restic
wrote, and restic reading it back (`restic check --read-data`, `snapshots`);
preserve's `prune` while a restic holds its lock (the hazard of
`crates/p-reserve/SPEC.md:591-595` in the other direction: rustic does not see
restic's lock); restic 0.18.0, the version the hosts run; a real provider
(rsync.net, a Storage Box); the parent of the first preserve backup after a
switch (rustic matches host and path; a ZFS mount path must stay
`/mnt/restic-snap/<dataset>`); device ids on a fresh ZFS mount
(`crates/p-reserve/SPEC.md:612`). A kit's ledger at the same path is refused
whole by preserve (`crates/p-reserve/SPEC.md:226-230`): a switch moves it away,
and the pairs start their grace period.

Nothing of this holds dai step one: its repositories do not exist yet and
only preserve will write them. It holds the switch of every existing
repository (tum, c-it-work, dai's `offsite` in step two), which stays one step
per repository with one program that prunes
(`crates/p-reserve/SPEC.md:587-590`).

### 8. The pieces

In procession (P) and fundament (F), then dai (D). **Bold: the smallest set
that carries dai step one.**

| Piece | What | Waits on |
|---|---|---|
| **P1** | `[target.sftp]`: every verb opens through `SftpBackend`; the pinned file, the key, the port | none |
| **P2** | `lock_file` and `--lock-wait` on every verb that opens a repository; `locked`, exit 75, the holder named | none |
| **P3** | `[source.dump]`: command, directory form, umask 077, stale dump removed, guard required, tag the name, removed once stored | none |
| **P4** | `reprovision` of a dump source: restore, `stop`, `load`, guard, bootstrap on proven absent or empty, `seed`; the JSON record | P1, P3 |
| **P5** | `verify` of a dump source with its `verify` command; `--register` (R1) | P3 |
| **P6** | the Linux release archive builds preserve with `engine-rustic`; a release tagged by the operator | P1 to P5 landed |
| P7 | `check --metrics`: the four families | none |
| P8 | retention `unlimited` and `keep_within` as a duration; `max_repack` | none |
| P9 | `[source.zfs]`: snapshot, mount path, tags, group lock, per-source deadline; ZFS verify by quarter | P2 |
| P10 | `.backup_excludes`, the upload window, `writer` | none |
| P11 | compatibility runs with restic in the guest (section 7), before any existing repository switches | P1, P8 |
| **F1** | the role installs preserve from procession's archive (`{path|url, sha256}` per architecture); restic and its pin go where no entry needs them | P6 |
| **F2** | `plan` renders one preserve file per restic entry and the unit commands; names and labels; the rules' pairs and annotations; zfs_send entries keep backup.json | the keys of P1 to P5 (fixed by this record) |
| **F3** | the role's reprovision for every restic entry through `preserve reprovision --format json`; the seed reads `preserve snapshots` | P4, F2 |
| F4 | the switch of existing repositories per site; the kit loses its restic engine | P7 to P11 |
| **D1** | dai's pages name preserve (`main/doc/by-hand.md:1057-1060`) and the repin | F1 to F3 |

What each of the two entries needs of the set:

- **booking** (`tree`, prune, no verify, dai `main/backups.yml:56-65`): P1,
  P2 (its run at 03:30 daily and its prune on Sundays at 03:40), P6, F1 to F3. Its
  tree source, its retention and `reprovision`'s initialisation are built.
- **chat** (`service`, prune, verify, dai `main/backups.yml:40-51`): all of
  booking's, and P3, P4 (its converge restores or proves empty before the
  service starts) and P5.

The cost, measured where it can be: six pieces in procession, three in
fundament and one in dai, against none for restic and the kit, which are
built. The logic P3 to P5 carry is, in the kit, about 70 lines for the dump
run (fundament `kit/backup_engines/restic_engine.py:189-260`), 165 for
reprovision (`kit/backup_engines/reprovision.py`) and 41 for the dump verify
(`:440-480`). Builder time was not measured. P1 to P3 can run at once; F2 can
start from this record's keys before P1 to P5 land.

## Consequences

- dai's chat and booking get their first backup only after P1 to P6, F1 to F3
  and D1 land, and they take no first converge before that: no window without
  a backup is opened.
- Hosts with a `zpool_class` target (tum) keep `fundament-backup` for
  zfs_send; the kit is not gone everywhere.
- Entered on acceptance in `crates/p-reserve/SPEC.md`: the `[target.sftp]`,
  lock, dump, register and metrics keys; the host's contract of this record;
  fundament's kit as replaced for restic targets on Linux.

## Corrections

- 2026-12-07: the example file of section 2 is not the file a host needs. It
  names no `ledger`, and only `run` gets `--ledger` (section 2,
  `crates/p-reserve/SPEC.md:551-555`): `prune`, `check`, `verify` and
  `reprovision` take start markers like `run` (`crates/p-reserve/SPEC.md:301-302`,
  `:470`, `:477`) and would close the books of an interrupted job in
  preserve's default ledger (`crates/p-reserve/src/config.rs:29`), which no
  collector reads, instead of the entry's textfile. And its dump source has
  `verify` without `scratch`, which makes the verify of `chat` `skipped`
  (`crates/p-reserve/SPEC.md:658`). The file gains, at its top,
  `ledger = "<textfile dir>/fundament_backup_chat.prom"`, the file `run` is
  given, and in `[source.dump]`
  `scratch = "/var/lib/fundament/restore/chat.verify"`, as fundament renders
  them (fundament `python/model/src/fundament_model/backup_plan.py:372`,
  `:419-422`). The decision is unchanged.
- 2026-12-18: section 4's row for ZFS sources says preserve decides what a source is, and section 2 says fundament
  derives one plain-word source for each dataset. The kit lists the descendants of a root dataset at every run, so a
  dataset made between two converges was backed up the next night; with preserve it is not, because it has no source
  and no pair, and no freshness alert would name the gap. A dataset made between two converges is no longer backed
  up by itself: the run that meets it ends failed and names it (`crates/p-reserve/SPEC.md`, `[source.zfs]`, "A
  dataset no source names"), and fundament declares it at the next converge. The decision is unchanged.
- 2026-12-18: section 2's row for the check result metrics says `--metrics <file>`, the four families and the labels the
  rule reads today, and leaves open where the label `backup` comes from: the rule reads the entry's name, `check` takes
  a target, and no key of the entry's file holds the name (a tree's source name is derived, the target is the
  repository's). `check` takes `--backup <name>`, a plain word, required with `--metrics` and refused without it, which
  fundament renders beside the file name `fundament_backup_check_<entry>.prom`; the label `target` is the target's
  name, as section 4 says for the ledger (`crates/p-reserve/SPEC.md`, "On a host", `check --metrics`). Decided by the
  mayor on 2026-12-18, as `--register` was, for the operator to object. The decision is unchanged.
