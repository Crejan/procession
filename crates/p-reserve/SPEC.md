# p-reserve - specification

Backups of a host or a workstation into a restic-format repository: runs
them, keeps them fresh, browses and restores them. One library, one daemon
with a command line, one desktop app. Binary `preserve`.

It is a new implementation of what two existing tools do today, each around
the restic command line:

- **Atticus** (macOS, Swift and shell): a menu-bar app with a Secure Enclave
  SSH key and an in-process SSH agent, a scheduler that waits for a good
  moment (idle, network, power), APFS snapshots as the source, retention,
  a snapshot browser, and `.attic` profiles for setup.
- **fundament's host kit** (Linux, Python, `fundament_host.backup_engines`):
  backups of ZFS datasets, trees and dumps, a freshness ledger published as
  metrics, a restore test, and a second engine (`zfs_send`) beside restic.

Both stay as they are. p-reserve does not change them; it replaces them where
and when it has proven itself. On a Linux host it replaces restic and the kit
for every restic target, and the kit stays for `zfs_send` (decided on
2026-12-07, "On a host: the contract with fundament" below).

License: MIT OR Apache-2.0.

Status: `p-reserve-core` holds the named outcomes, the freshness bands, the
ledger with its Prometheus textfile, the health rule, the start marker of a
writing job, the engine trait and the engine on `rustic_core`
(`snapshots`, `list`, `dump`, `restore`, `backup` of a tree, and `reprovision`; behind the cargo feature
`engine-rustic`), with tests. `preserve health` works from the ledger file;
`preserve snapshots`, `ls`, `restore`, `run` and `reprovision` work in a build with the engine, and
`preserve serve` runs the daemon with the state, jobs and events of its socket, reads snapshots from
repositories it holds open, restores from them as a job and, where one is configured, keeps a schedule (below); on a Mac reading contents asks
for the person's yes (below; not run on a Mac); `preserve catalog` lists
the verbs. No other verb does anything, the desktop app has no window.

## Problem

- **Every question pays for a start.** restic has no long-running mode. Each
  `restic ls` connects, loads the whole repository index and exits. A browser
  on top of that either waits per click or speculates with read-ahead, and
  both were tried in Atticus. The cost was observed there, not measured.
- **Every rule exists more than once.** In Atticus the app and the shell
  scripts each decide what the last success was, what "overdue" means and how
  the daemon is installed; four parsers for "last success" had drifted apart.
  fundament decides the same things a third time in Python.
- **The interface is text.** Both tools classify exit codes, pick lines out of
  a log and match stderr against patterns. A repository library returns
  values instead.

## Scope

- One machine: a workstation with one user, or a host with declared sources.
- Repositories in the restic format, reached over SFTP first.
- Sources: a directory tree; a filesystem snapshot of one (APFS, ZFS); the
  output of a declared dump command.
- Scheduled and manual runs, retention, repository check, restore test,
  listing, browsing, restoring.
- Non-goals: no replacement for `zfs_send` (it stays an engine of
  fundament); no multi-machine dashboard; no fork of restic; no FUSE mount
  in v1; no Windows in v1.

## Architecture

```
preserve CLI ─────┐
preserve-gui ─────┼──> p-reserve.sock ──> preserve serve
(browser, later) ─┘     requests, events    ├─ p-reserve-core
                                            │    ├─ engine (rustic_core): repositories held open
                                            │    ├─ ledger, freshness, policy
                                            │    └─ platform seams (below)
                                            └─ schedule
```

- **The daemon holds repositories open.** Opening one (connecting, loading
  the index) happens once per session; listing a directory after that is a
  lookup. This is what removes the per-click cost, and it is why there is a
  daemon at all rather than a tool that is spawned.
- **Front ends are clients.** The CLI, the desktop app and any later web
  view talk to the daemon over a Unix socket and hold no backup logic. This is
  p-layer's shape (`player serve` behind a socket), and identity can come from
  the socket the same way.
- **Jobs belong to the daemon, not to a connection.** Closing a connection
  cancels only what was asked as bound to it: browsing, a preview or dump for
  display, subscriptions. A backup, a prune, a check and a restore are jobs:
  each has an identifier, goes on when the connection that started it closes, is
  cancelled only by an explicit message naming it, and a front end that connects
  later lists the running jobs and attaches to their events. The protocol is
  `doc/socket-protocol.md` (accepted by the designer as the protocol to build
  on); the decisions are `preserve-jobs-outlive-their-connection` and
  `preserve-serves-only-its-own-uid`. Only the daemon's own uid is served. One
  thing about a job is persisted: a start marker, written before a writing job
  begins and removed with the ledger entry; a marker left behind becomes, at
  the next start, a `failed` entry with the cause `interrupted`
  (`p_reserve_core::marker`).
  `cancelled` means no snapshot was written and never touches the ledger; a
  stored snapshot always does.
- **The core decides, once.** What a run's outcome is called, which freshness
  band a source is in, which pair last succeeded: one function each, in
  `p-reserve-core`. A front end that needs words for a band maps the band,
  never a timestamp.
- The CLI also works without a running daemon for one-shot verbs on a host
  (`preserve run` from a systemd unit): it opens the repository itself.

## Crates

| Crate | Binary | Role |
|---|---|---|
| `p-reserve-core` | - | Library: outcomes, freshness, ledger, the engine trait, later the engine, sources, policy and the platform seams |
| `p-reserve` | `preserve` | The command line and the daemon (`preserve serve`) |
| `p-reserve-gui` | `preserve-gui` | Desktop app: tray icon and a window onto the daemon |

`p-reserve` does not depend on `p-roc`. It follows the workspace conventions:
`--format json` with `schema_version`, configuration in `/etc/p-reserve.toml`
(on a Mac in preserve's state directory) with every key optional, a spec per crate, versioned and tagged on its own.

## Core

Implemented, with tests:

- **`Outcome`**: `ok`, `incomplete`, `deferred`, `no-repository`, `locked`,
  `wrong-password`, `timed-out`, `not-run`, `failed`. The names are
  fundament's (`restic.py`), plus `deferred` for Atticus's "a gate said wait",
  which today is an exit code 0 that only a log line tells from a success.
- **`Freshness`**: `pending`, `fresh`, `overdue`, `stale`, cut at
  `fresh_within` and `stale_after`, with a grace period for a source that
  never succeeded. Only `stale` asks for attention.
- **`Ledger`**: per (source, target) pair the last success, the bytes it
  added, how many files it could not read, the first attempt of a pair that
  never succeeded, the last outcome.
  A failure keeps the last success so the pair ages; a deferred run is never
  a success, but it starts the grace period of a pair that has none yet; a
  pair leaves only when it is no longer declared.
- **`Engine`**: an opened repository: `snapshots`, `list`, `dump`, `restore` and `backup` of a tree or of one file.
- **`Run`**: how one run of one pair ended. A snapshot with unreadable files
  is `incomplete`, never `ok`, and `Run::stored` is the one place that says so;
  a run that stored a snapshot also carries what the snapshot holds (`Run::holding`: files and bytes from the engine's
  summary, `total_files_processed` and `total_bytes_processed`, never a walk of the snapshot);
  the run over several sources is the worst of its sources' outcomes
  (`Outcome::worst`; the order among the failures is a proposal, only
  "`ok` < `deferred` < `incomplete` < any failure" is settled).
- **`Textfile`**: the ledger as the Prometheus textfile fundament publishes
  today (its three families under a configurable prefix, `preserve_` by
  default) plus `backup_last_unreadable_files` and
  `backup_last_outcome{outcome=...}`, so that `health` can read everything
  from the file. Three more families carry what the last snapshot holds, from the engine's summary:
  `backup_last_snapshot_files`, `backup_last_snapshot_bytes` and `backup_previous_snapshot_files` (the files of the
  success before); nothing of fundament reads them, as for the maintenance families. Written atomically with an explicit mode (0644, whatever the
  umask), read back strictly: a malformed file is an error and never an empty
  ledger (which would read as stale everywhere); a missing file is the first
  run.
- **`marker`**: the start marker of a writing job (see "Architecture", jobs).
  The ledger also records when the last run of any outcome was recorded
  (`backup_last_attempt_timestamp_seconds`) and an optional cause (`interrupted`,
  a label of `backup_last_outcome`).
- **`health`**: the level of every declared pair, from one rule (below).

### Health

`preserve health` reads the ledger file and the configuration, needs no
daemon, and its exit code is for a monitor:

| Code | Meaning |
|---|---|
| 0 | ok: every pair is fresh and its last run was clean |
| 1 | warning: some pair is overdue, its last run was `incomplete` or failed, its last snapshot could not read some files, or (on a Mac) its last snapshot holds no file or far fewer than the one before |
| 2 | critical: some pair is stale, or declared and never seen |
| 3 | unknown: the ledger or the configuration could not be read or understood; nothing is said about the pairs |
| 4 | usage error |

No code has two meanings. Per pair, the level is the loudest of: the
freshness band (`overdue` warning, `stale` critical); the last outcome
(`incomplete` and every failure are warnings, `ok` and `deferred` are not);
files the last successful snapshot could not read (any: warning); on a Mac only, what the last snapshot holds
(below). So an
`incomplete` snapshot counts for freshness and is never shown as `ok`; a
failure keeps the pair a warning until its age makes it critical, and
repeating a failure raises nothing. **Only a success moves freshness.** A pair
that never succeeded is pending for its grace period, counted from its first
attempt, and critical after it, however many attempts, failed or deferred, come
later and however recent the last one is; it is never fresh and never "up to
date". A declared pair the ledger has not seen is critical. Without declared
pairs, every pair in the ledger is reported.

Per pair `health` carries `last_snapshot`, `{files, bytes, previous_files?}`: what the snapshot of the last success
holds, from the engine's summary (`files` and `bytes` of the tree it took in, with what was left out not counted, and
not what it added to the repository), and `previous_files`, the files of the success before. The member is absent where
the ledger has no count (a success recorded before the counts were kept). **On a Mac only** two reasons judge them:
`empty-snapshot` where `files` is 0, and `snapshot-shrank` where `files` is below half of `previous_files` and
`previous_files` is at least 100; each is a warning (exit code 1). The second ends with the next snapshot that does not
shrink again, since `previous_files` then is the shrunk one. A person's excludes that leave out everything are seen
this way, after the job is gone. **On a host** the counts are recorded and shown and judge nothing, so a host's level,
exit code and reasons are what they were, and so is the contract with fundament ("On a host: the contract with
fundament"): its three families keep their names, and the three new ones are read by nothing of it.

Per declared target, `health` also says how its last prune, check and restore
test ended ("Keeping a repository in order"): `targets`, each `{target, level,
reasons, prune?, check?, verify?}`, a job as `{at, result, last_success?,
cause?}`. One whose last record is `failed` is a warning of the target and of
the whole (exit code 1), with the reason `prune-failed`, `check-failed` or
`verify-failed`; no backup lifts it, only an `ok` of the same job. A job never
run or only skipped is no warning.

Limits: `fresh_within` 26 hours, `stale_after` 72 hours, `first_run_grace` one
hour. They are provisional and **assume a daily schedule**; the file's
`[freshness]` changes them for every pair, and a `[[pair]]` sets its own (a
weekly pair is not judged by a daily one).

On a Mac `fresh_within` and `stale_after` are the site's, from pledge's answer
to `backup.target` ("Reading a repository"), for every pair; a configuration
that sets either is refused at load, and `first_run_grace` stays the file's.
Where no answer gives them (pledge does not answer, keeps no target, refuses,
or states numbers that are not two limits of 1 to 8760 hours with the second
above the first), the pairs are judged by the built-in 26 and 72 hours, each
carries the reason `limits-unknown` and none is better than a warning. The
numbers do not decide whether a repository is opened.

The configuration (`/etc/p-reserve.toml`, on a Mac `p-reserve.toml` in
preserve's state directory; TOML because a person writes it) is
read as strictly as the JSON settings files: a regular file, owned by root or
the running user (`p_act::settings::check_owner_and_mode`, not a copy), no group
or other write bit, an unknown key refused, a key given twice refused, at most
1 MiB, and no error text carries a value from the file. A repository password is
never in it: a path to a 0600 file, or the key store.

The ledger file (mode 0644, whatever the umask, readable by the metrics
exporter) holds what a local user may read: source and target names, outcomes,
times, byte and file counts. A configured name of a source or a target is a plain
word, `[a-z0-9][a-z0-9._-]{0,63}`: no slash, no upper case, not `.` or `..`. That
is what goes into the ledger, the metrics' labels and the socket's messages; the
path it stands for stays in the configuration. A configuration with a name outside
the class is refused at load, with the name (cut, printable) and the rule. It holds no
repository address, no credential, no path from inside a home directory.

### Reading a repository

Strings from outside (a file name in a snapshot, a host, a path, a tag) are
shown through `p_ermit::text`, never raw: a control character (C1 included), a
bidirectional mark, a line or paragraph separator or a byte that is not UTF-8 is written as visible literal
text (`\u{202e}`, `\x{ff}`), reversibly, and a record that holds one says
`"escaped": true`. Each field has a bound on the escaped text (a name 1024
characters, a path 8192, a host or a tag 512; proposed) and a record that was
cut says `"clipped": true`.

Two facts about what the engine does, not about our code:

1. **A name that is not UTF-8 is carried as bytes** (`Node.name` is a byte
   string from the engine to the output, never `to_string_lossy`) and shown
   escaped, so two different names never show alike; `restore` writes the real
   name, bytes and all. A file is named to `dump`/`restore` by a `&str` path, so
   a file whose name is not UTF-8 is reached by restoring its directory.
2. **A snapshot written by restic after the engine opened the repository is
   listed at once and its data is unreadable until the repository is reopened,
   never wrong bytes** (`failed`, "Tree ID ... not found in index"). The rule
   that follows: the daemon, on that failure, reopens the repository **once**
   and retries, and reports the failure if it fails again. The one-shot CLI
   opens the repository once per invocation, so it only meets this when a writer
   races it within one run; it does not retry, reports `failed` and the operator
   runs it again.

The engine's own words (rustic quotes paths and repository data) are never in
the JSON: an `error` record has the outcome (a closed code) and nothing else;
the text goes to stderr, escaped and cut at 512 characters. The ledger and the
markers are preserve's own state files and are read strictly: a name outside
`[a-z0-9][a-z0-9._-]{0,63}` refuses the whole file (the line, never the
value), and nothing is written whose names break it. A ledger of another tool
(fundament's names are dataset paths such as `tank/home`) is not read; taking
one over would be an explicit, one-time import run knowingly by an operator.
No import is built and none is planned for now: fundament runs at the owner's
home site, whether a ledger exists there is unknown, and no regard is taken of
it for the time being. The ledger stays preserve's own file.

The engine is a cargo feature, `engine-rustic` of `p-reserve` (and of
`p-reserve-core`), off by default: `rustic_core` and `rustic_backend` are about
500 crates and minutes of build. Both release archives, Linux and darwin, build
preserve with it ([packaging](../../ci/package/README.md)); the darwin one has
not been built on a Mac. A build without it still has everything else
(core, ledger, health, freshness, configuration); `snapshots`, `ls` and
`restore` then fail with the outcome `not-run` and the words "this build has no
repository engine", exit 3, and `preserve catalog` does not mark them
implemented. Test it with `cargo test -p p-reserve --features engine-tests`.

`preserve snapshots <target>`, `preserve ls <target> <snapshot> [path]` and
`preserve restore <target> <snapshot> <path> --to <destination>` open the
repository themselves (no daemon), through `RusticEngine` on `rustic_core`;
`--format json` carries `schema_version` and one record type per verb
(`snapshots`, `ls`, `restore`, and `error` with the outcome's name). Nothing
here writes to a repository. A snapshot is `latest`, an id or a prefix of one.
On macOS `ls` and `restore` ask for the device owner's yes (Touch ID or the login password) before they open the
repository, at most 60 seconds, so that a program that starts the signed preserve does not get past the daemon's
question ([the ADR](../../doc/adr/what-widens-on-preserves-socket.md), point 3). The prompt names what is asked, the
target and the program that started preserve. It comes after the arguments and the configuration are accepted and
before the password is read and the target's lock is taken. Without the yes the verb ends `not-run` and opens
nothing. `snapshots` asks nothing, and a build without the engine has nothing to ask for. Linux asks nothing. Not run
on a Mac. `check` and `verify` ask there too ("Keeping a repository in order").
A target is a `[[target]]` of the configuration: `name`, `password_file`, and
where its repository is, in one of two forms, never both: `repository` (a local
path, or `opendal:sftp`, `rest:...`; not empty) with optional `options`, or the
table `[target.sftp]`:

```toml
[target.sftp]
host = "backup.example"            # as the pinned file names it
port = 22                          # 22 when left out
user = "chat"
path = "chat"                      # absolute, or relative to the account's home
known_hosts = "/etc/backup/known_hosts"  # the only host keys that are trusted
identity = "/etc/backup/chat.key"  # a private key file
```

Every key of the table but `port` is required. Every verb that opens a repository, the
daemon's jobs and reads included, opens such a target through
`p_reserve_core::sftp::SftpBackend` (see "Risks, and what is known"): no agent,
`/usr/bin/ssh`, 20 seconds for the connection to come up. The values are judged
when the repository is opened: one that is refused, or a `known_hosts` or
`identity` that is not a file, is `not-run`; a connection that does not come up
(an unreachable server, a host key that is not the pinned one, a refused key) is
`failed`.
A target of either form takes an optional `lock_file`, and `writer` (below, "On a host"); a `[target.sftp]` also the upload limit.
On macOS a `[[target]]` in the configuration is refused at load, with the
rule named: on a Mac a target comes from the site (ADR
`on-a-mac-preserve-backs-up-only-to-the-sites-target`). There preserve has one
target, `site`, which every `[[pair]]` names. The configuration says of it only
`[site.retention]` and `[site.check]` (the tables of "Keeping a repository in
order"); `[site]` is refused elsewhere.

- Every verb that opens a repository, in the daemon and on the command line,
  takes the host, port, user, path and host key from pledge's `backup.target`
  just before it opens it, and keeps no copy. A p-reserve whose signature
  names a team asks only over pledge's XPC service
  `de.c-it-work.procession.pledge.target`, with the requirement on that team's
  `de.c-it-work.procession.pledge` set on the connection before anything is
  sent: no socket, path or environment takes part, and what another program
  answers under that name is not delivered (ADR
  `preserve-asks-pledge-for-its-target-over-xpc` in `doc/adr/`). A build
  from the checkout whose signature was read and names no team has no
  requirement to set: it asks on pledge's
  `control.sock` in the user's temporary directory as the system gives it,
  never as the environment or an argument says, and says on its standard
  error at each question that nothing proves that pledge answers there. The
  daemon's reads ask when they open the repository, which they then hold.
- Whether a p-reserve is a release's is built into it:
  `ci/package/package.sh` sets `PRESERVE_PACKAGE_RELEASE` for a Mac release.
  A release's p-reserve whose signature names no team, or none that is a team
  identifier, and any p-reserve whose signature cannot be read, which is not
  the same as naming no team, asks nobody: it opens neither pledge's sockets
  nor a connection to its services, says why on its standard error, and every
  verb that needs the target ends `failed` with the cause `own-signature`
  (`health` and the daemon's `status` have no limits then, as without an
  answer; ADR `a-release-build-never-takes-the-development-form` in
  `doc/adr/`).
- Without a usable answer a verb ends `failed` with a cause: `no-backup`
  (pledge keeps none), `unavailable` (pledge cannot give it, or gave a value
  that cannot be used), `refused` (pledge says no, or closes the connection
  because it does not admit this program) or `pledge-unreachable` (nothing
  answers, or what answers does not satisfy the requirement on pledge, which
  the words say); `own-signature` where nobody was asked (above). The cause is
  in the
  ledger of a pair, in the `error` and `pair` records and in a
  daemon's job.
- preserve's state directory there is `~/Library/Application Support/p-reserve`,
  home by the user database, mode 0700. The repository password lies in
  `repository-password` in it, mode 0600, and the `known_hosts` that holds the
  answer's host key is written anew before each use. Without the password file
  a verb is `not-run` and names `target-from-site`.
- Without `--config` and `--ledger` the configuration is `p-reserve.toml` and
  the ledger `ledger.prom` in that directory, with the markers beside the
  ledger; every verb and the daemon read the same two. Whoever writes the
  ledger there first makes the directory for this user alone.
- The login names no identity file: `ssh` takes what the agent offers
  ("Platforms"). The target has no `options` and no `lock_file`.
- `preserve target-from-site [--format json]`, and the daemon's request
  `target.from-site`, are the setup's step that makes the repository password
  (record `a-mac-gets-its-backup-target-from-the-site-bundle`): where pledge
  keeps a target and no password file is there, preserve writes one of 32
  random bytes (43 characters) and gives it in that one output or answer, never
  again, and in no log, event or job. A password that is there is never
  replaced. An output or answer that is lost leaves the password in its file.
- `preserve adopt site [--retire] [--config FILE] [--format text|json]` (macOS only; elsewhere a usage error, exit 4;
  no request of the daemon) takes over a repository another program, Atticus, made, by adding preserve's own key (record
  `on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key`, option B, accepted by the operator on
  2026-12-18). The old password is read once, from the terminal without echo or as one line of standard input of at most
  1 KiB, and goes into no argument (an argument it does not take is not echoed), environment variable, log, event, job
  or record. Before anything the verb asks the device owner's yes. In order: preserve's `repository-password` must be
  there (else `not-run`, naming `target-from-site`); a location with no repository is `no-repository`, and nothing is
  made; the old password opens a key or the verb is `wrong-password` and nothing changed; where preserve's password
  opens no key yet, preserve adds one and then opens the repository with its own password alone, or the verb is
  `failed` and says what was added; with `--retire`, and only then, the key the old password opened is deleted through
  the repository opened with preserve's key (the key a program uses is never the one it deletes), unless the old
  password opened preserve's own key, and the verb finds that the old password opens nothing and preserve's still
  does. No other key is touched, `repository-password` is never written, and a second run adds nothing. Without
  `--retire` the old program keeps opening and writing the repository. The JSON record `adopt` carries the
  repository's id and version, `keys` (`before`, `after`, `own`, `old`, `added`, `deleted`, `others`: ids only), the
  number of snapshots, the `newest` snapshot (time, host, paths, tags, `program_version`, empty where the program
  recorded none) and `parent`: whether the next backup of the source `home` finds a parent (same host, same path), and
  which snapshot. The sweep's tests of it are
  `adopt_never_initialises_never_replaces_the_password_and_deletes_only_the_key_the_old_password_opened`,
  `the_old_password_reaches_no_argument_log_or_record` and
  `after_retire_the_old_password_opens_nothing_and_preserves_does`, each against a repository restic 0.18.0 wrote in
  the account of a local `sshd`, and
  `a_first_backup_over_snapshots_restic_wrote_of_the_same_tree_under_another_path_stores_no_blob_the_repository_holds`
  (a key the engine added opens the repository for restic; 1.4 KB, trees only, stored for a 600 KB file). Not run on a
  Mac; where the switch is run is the hand session's own script (the record `a-macs-hand-session-writes-only-beside-a-real-repository-and-the-switch-follows-it`, D3).

Built and tested on Linux against a model of pledge's answer, a model of
libxpc and a local `sshd`, type-checked for macOS, never run on a Mac. The
site's freshness limits (`fresh_within_hours`, `stale_after_hours`) are taken
from the same answer, by `preserve health` and the daemon's `status` and
`health` each time ("Health"), and so is a retention the site sets, by each prune ("Keeping a repository in order").
The password is only ever in the file named by `password_file`, which must be a
regular file owned by root or the running user with no group or other
permission; it is never an argument, an environment variable or in the
configuration. A restore never overwrites or deletes: the destination is
absolute and does not exist (a file) or does not exist or is empty (a
directory, whose contents are restored into it). A restore that breaks off while
the data is read or written (a damaged pack, a lost connection, a full disk;
the engine panics there and preserve catches it) is `failed`, and what it wrote
so far stays.

| Code | Meaning (snapshots, ls, restore) |
|---|---|
| 0 | done |
| 3 | failed: the outcome is named (`no-repository`, `wrong-password`, `failed`, or `not-run` for a configuration or password file that was refused, a target this machine is not the writer of, or a yes that was not given on a Mac) |
| 4 | usage error |
| 75 | `locked`: the target's lock was not had; the holder is named on stderr (as for every verb that opens a repository) |

### Writing to a repository

`preserve run` and `preserve reprovision` write to a repository. Like the reading verbs they open it
themselves (no daemon), through `RusticEngine`, and read the password only from the target's `password_file`.
Before either starts, the markers of jobs that began and never ended become `interrupted` ledger entries, and
a marker of its own is written and locked for the life of the job (`p_reserve_core::marker`); the ledger is
written once before anything is backed up, so that a ledger that cannot be written stops the run before it
stores anything. Every program that changes the ledger (these verbs, `prune`, `check`, `verify` and the daemon)
reads, changes and saves it under one lock, the file `.<ledger's name>.lock` beside it (0600, left in place; a
textfile collector reads only `*.prom`), so that none drops what another saved meanwhile, a failed check that holds
the daemon's prune among it. A lock not had within 60 s fails the write. Reading the ledger takes no lock.

The configuration gains `[[source]]` (`name`, by the same rule as every name, and either `path`, an absolute
directory without `..`, or the table `[source.dump]` of "On a host" below) and `marker_dir` (an absolute path;
by default `markers` next to the ledger). A `[[pair]]` names a declared source and a declared target; `run`
backs up every declared pair, one after the other (what a dump source does around its backup is "On a host"
below):

- The engine's `backup` stores a snapshot of the directory, tagged with the source's name, and reports the
  snapshot, the bytes it added, how many files it holds and how many entries it could not read. An entry that
  cannot be read is left out and counted, and the snapshot is stored: the run is `incomplete`, never `ok`
  (`Run::stored`). The latest snapshot of the same host and path is the parent, so a second backup stores
  what changed.
- The repository is opened for each pair. An engine's index is the one of its opening and does not hold what
  its own backup stored, so a second backup through the same engine would store its blobs again: the engine
  refuses it (`failed`), and `run` opens the repository again per pair.
- Every pair gets a ledger entry, saved as soon as the pair is done. A pair that cannot start (a password
  file that is refused, a repository that is not there, a wrong password, a tree that is not there) is
  recorded with its outcome, keeps its last success so that it ages, and the next pair goes on. The marker
  ends with the last of them.
- Exit codes of `run`: 0 every pair stored a clean snapshot; 1 the worst is a snapshot with entries that
  could not be read (`incomplete`); 3 some pair stored none, and the worst outcome is named; 4 usage error; 75
  every pair that stored none is `locked`.
  `--format json` gives one `run` record: the worst outcome and per pair `source`, `target`, `outcome`,
  `added_bytes`, `unreadable` and the `snapshot` id when one was stored; the engine's own words go to
  stderr in text output and never into the JSON.

`preserve reprovision <target>` makes the repository of a target when it is **proven absent**, and
otherwise writes nothing to it (what it does for the dump sources paired with the target is "On a host"
below). Proven absent is all of: the repository's `config` is not there; no key, snapshot,
index or pack file is there; the repository's directory holds nothing at all or is not there. A location
that cannot be looked at is not proven absent: an unreachable server, a refused host key or key, a
directory that cannot be read, a path that is no directory are `failed`, and nothing is made ("could not
tell" is never "empty", as in fundament). A config lost beside surviving files, or a directory with
other files, is `failed` too. Where a repository's config is there, the answer is `exists`, without
opening it or trying the password, unless a dump source needs its snapshots listed. The job's marker covers the
declared pairs of the target and no ledger entry is written. Exit 0 done, 3 for a failure, 4 usage, 75 locked.
`--format json` gives one `reprovision` record: `target`, `repository` (`initialised`, `exists`, `absent` or `unknown`:
"On a host" below) and `dumps`, empty without a dump source. Why it failed goes to stderr in both formats. For a
`[target.sftp]` the same rules are `p_reserve_core::rustic::reprovision_sftp`.

### Snapshots as the source on a Mac

Built as the record [`mac-snapshots-through-a-root-helper`](adr/mac-snapshots-through-a-root-helper.md) has it,
modelled and type-checked here, never run on a Mac (the hand script `mac/hand-test/helper-run.sh` is the run):

- **The helper**, `preserve-helper` (the second binary of the crate), is a launch daemon of the system, started by
  `launchd` at the first message and ended when it holds nothing and no connection is open. It speaks XPC on one
  Mach service, `de.c-it-work.procession.preserve.helper`, with the code signing requirement of preserve (the team of
  its own signature, the identifier `de.c-it-work.procession.preserve`) on every connection
  (`p_ermit::xpc`, shared with pledge's key holder). Three verbs, `take`, `release` and `status`
  ([the protocol](doc/helper-protocol.md)); no argument from a peer but a hold's number. One hold per user at a
  time; a connection that ends releases its holds. It mounts under
  `/private/var/run/de.c-it-work.procession.preserve.helper/<uid>/<hold>`, a directory per user made 0700 and owned
  by that user, and records every snapshot it took by exact name in
  `/private/var/db/de.c-it-work.procession.preserve.helper/holds.json` before it answers `take`; at its start it
  unmounts and removes every snapshot named there and nothing else. It runs `tmutil localsnapshot`,
  `mount_apfs -s <name> -o rdonly,nobrowse`, `umount` and `tmutil deletelocalsnapshots` from fixed paths with an
  environment of `PATH` only, and never serves a peer of user 0.
- **A `[[source]]`** takes `snapshot = "required" | "preferred" | "never"`. Left out it is `required` on a Mac and
  `never` elsewhere. A source on the Data volume (by device) with a mode other than `never` is read from the mount
  of a hold and recorded under its own path (`Engine::backup_as`), so that its snapshots keep one path and the
  latest of it is the parent; a source off the volume is read live. A mount the helper names outside its own
  directory is not read. With `required`, a helper that cannot be reached or refuses fails the pair, with the
  cause `helper-unreachable`, `helper-needs-file-access` (the helper's code `helper-needs-full-disk-access`) or
  `helper-refused`; with `preferred` the tree is read
  live and the run says so on standard error. The hold is released when the backup of the pair has ended, whatever
  its outcome. The run's JSON record gives `read` (`snapshot` or `live`) per pair that stored a snapshot and `cause`
  per pair that failed for one. A backup job of the daemon, requested or scheduled, goes the same way; its job record
  carries neither: the cause is in the ledger and in `health`, and a snapshot it did without is a line of its log.
  The helper gives one user one hold, so of two backups at once (jobs for two targets, or `preserve run` beside the
  daemon) the second is refused, and fails with `helper-refused` where its source is `required`.
- **Full Disk Access**: a run on a Mac, before its first pair, and the daemon, before each backup job, open one file
  macOS shields (`/Library/Application Support/com.apple.TCC/TCC.db`), read-only, and close it unread: `granted`,
  `missing` or `unknown`. `missing` starts no backup: each pair is a ledger entry `failed` with the cause
  `no-file-access`, a warning in `health` until its age makes it critical (the existing rule), and the words of the
  command line say how to grant it. `unknown` goes on and says so. The daemon's `status` carries the answer as
  `file_access`, from the same check made anew for each `status`; where there is no such grant (Linux) the member is
  absent. `health` does not carry it and no topic reports it.
- **Not built, not known**: the package places the helper and its launch daemon (`ci/package`), but none of it has run
  on a Mac; which file is the right probe on each macOS version, whether `mount_apfs` needs the helper to hold Full
  Disk Access, whether the name read from `tmutil` mounts, what a thinned snapshot does to a run: the hand
  checks H1 to H10 of the record. The Swift of the key holder keeps its own listener
  (`crates/p-ledge/mac/src/real/XpcService.swift`); the libxpc calls of both programs are `p_ermit::xpc`.

### A Mac without a settings file

On a Mac (targets from the site) preserve backs up the person's home without a settings file, by the pattern of Atticus
(the operator's answer of 2026-12-15: "an include list, default the user's home, with adjustable default excludes").
What Atticus does is known from the operator's reading of its source, not from the source: where this section rests on
that alone it says so. An absent `p-reserve.toml` reads as an empty one, for the daemon and for every verb that reads the
default file, and each of the three defaults below applies where the file does not declare its own part: a file that
declares a `[[source]]` has no `home`, one with a `[schedule]` keeps that schedule, one with a `[site.retention]` keeps
that retention unless the site binds one. Elsewhere nothing of this applies: a host without `[[source]]` backs up nothing, as before.

- **The source.** Where the file declares no `[[source]]`, preserve declares the source `home`: the home of the running
  user by the user database (as the state directory is found, never `HOME`), `snapshot = "required"`, and the pair
  `home` to `site`. Its ledger, health and jobs are those of any pair. Where the user database names no home there is
  no such source.
- **What is left out of a backup** (`p_reserve_core::leave_out`). Two lists, applied together:
  - *Always left out*, by preserve and not by any file, from every source of a Mac that contains them: preserve's own
    state directory (`~/Library/Application Support/p-reserve`, which holds the repository password: only the person
    holds it and preserve keeps no other copy, so a copy in every snapshot would be one) and pledge's default state
    directory (`~/Library/Application Support/pledge`, which holds the VPN key in the clear and the key store: a copy
    would outlive a revocation in every monthly snapshot and restores to no use, since a new Mac gets its keys and its
    repository password from a setup, never from a backup). A pledge started with another `HOME` or `--state-dir` is not
    covered: preserve names the places the user database gives.
  - *The excludes*, for every source of a Mac. Without the person's own file: the default list below, built into
    preserve. Where the person's file `~/.backup_excludes` (in the home by the user database, whatever the source) is there, it
    **replaces the default list whole**; an empty file leaves out nothing but the always list. The file is read as the
    settings files are: a regular file, not a link, owned by the person, no group or other write bit, at most 64 KiB,
    UTF-8. One pattern per line; white space at both ends of a line is not part of it; an empty line and a line that
    starts with `#` are skipped; a line that starts with `!` is refused (no pattern takes something back in). A pattern
    means what restic's `--exclude` makes of it: `*` and `?` within a name, `**` across directories and as a whole name; a
    pattern that does not start with `/` matches at any depth below the root of the source it is matched in
    (`Downloads` is every directory of that name), one that starts with `/` names a path from that root. No `~`, no `$`
    and no environment is expanded. A directory that matches is left out with all it holds. The file is read anew before
    each backup.
  - *A file that cannot be used* (another owner, a write bit, a link, not a regular file, too large, not UTF-8, a refused
    line, a line that is no glob: an unclosed `[` or `{`, a trailing backslash, `**` inside a name) fails the backup
    with the cause `excludes-refused`, the number of the line where a line is refused, and stores nothing. preserve
    never falls back to the default list: a person who left something out may have done so because it must not leave
    the Mac. The words carry no pattern of the file.
- **The default list** (Atticus' `backup_excludes_macos.default`, as read by the operator's session in Atticus a1ada83):
  `.Trash`, `Library/Caches`, `Library/Logs`, `Library/Containers/*/Data/Library/Caches`,
  `Library/Developer/Xcode/DerivedData`, `Library/Developer/CoreSimulator`, `Library/CloudStorage`,
  `Library/Mobile Documents`, `Library/Group Containers`, `Library/Application Support/FileProvider`,
  `Library/Application Support/LogiOptionsPlus/sentry_db_*`, `Library/HTTPStorages`, `Library/Biome`,
  `Library/Suggestions`, `Library/PersonalizationPortrait`, `Library/Trial`, `Library/Finance`, `Library/Stickers`,
  `Library/StatusKit`, `Library/HomeKit`, `Library/LanguageModeling`, `Downloads`, `.cache`, `.npm`, `.cargo/registry`,
  `.rustup/toolchains`, `node_modules`, `.venv`, `target`, `.build`, `__pycache__`, `*.vdi`, `*.vmdk`, `*.iso`, `*.dmg`,
  `*.sparseimage`. `Library/Group Containers` holds the local data of some of Apple's apps (by general knowledge of
  macOS, the "On My Mac" account of Notes; not checked on a Mac): a person who keeps such notes writes their own file.
- **The schedule.** Where the file has no `[schedule]`, the daemon keeps this one: `every = "45m"`, `idle_for = "3m"`,
  `max_age = "90m"`, `network = true`, `reachable = true`, `external_power` not asked (a laptop on battery all day would
  otherwise go without a backup until it is stale). A run waits for three quiet minutes from 45 minutes after the last
  snapshot and is forced from 90 minutes; the network and the target hold it either way. What Atticus asks beyond that is
  not built ("The schedule", Not built). The person changes it in the app within bounds ("What a person changes of
  what is backed up").
- **The retention**, in this order, the first that is there: the site's, from the bundle's `backup.retention`, which binds
  (a `[site.retention]` in the file is then not used, and the daemon's log says so when a prune first goes by the site's
  and again each time what the site sets changes); the file's `[site.retention]`; else Atticus' preset Standard: `keep_hourly = 48`, `keep_daily = 14`, `keep_weekly = 12`,
  `keep_monthly = "unlimited"`. The site's is read from pledge's answer to `backup.target` each time a prune starts, as
  the freshness limits are, and kept nowhere: a prune of the daemon, on the command line or by the person goes by it.
  An answer whose retention cannot be used does not leave the file's in its place: that prune fails. Retention is on, so that a Mac is never without one, and a prune follows a scheduled backup
  at most every 24 hours ("Keeping a repository in order"). The person's own, where the site and the file set none, is
  one the app changes ("What a person changes of what is backed up").
- **Freshness** is the site's, from the bundle, as before ("Health").
- **What the person may change, and where.** Their own `[[source]]` (and `[[pair]]`) in `p-reserve.toml`, which
  takes the home out of the defaults; their own `[schedule]` and `[site.retention]`; and their excludes in
  `~/.backup_excludes`. By editing those files, then starting the daemon again (the configuration is read once at
  start; the excludes file is read at each backup); and, for the sources, the excludes, the schedule and the retention,
  in the app, which asks the daemon ("What a person changes of what is backed up"). What no file changes: the always list, the target and the
  site's freshness limits. A person's excludes may take out anything, their whole home included (the operator's
  answer of 2026-12-15 was "as Atticus", which lets the person adjust the excludes): coverage is the person's,
  freshness is the site's.
- **What shows a backup of nothing, and what does not.** The `files` of a finished `backup` job (`jobs` and `status.jobs`,
  "The daemon") is the number of files its snapshot holds, for as long as the daemon lists the job. `health` and
  `status.health` carry what the last run added (`last_added_bytes`), what could not be read, and the files and bytes of
  the last snapshot (`last_snapshot`, "Health"), which stay after the job is gone: a person's excludes that leave out
  everything show as the reason `empty-snapshot` on a Mac.
- **The app** shows of it what the socket carries: in Setup and Backup the sources with their paths (`sources`), the
  schedule (`every`, `max_age`, each pair's state, next time or holds), and the last prune in Repository; in the pane
  "What is backed up" the sources, where they come from, and the excludes, in Backup the schedule and in Repository the
  retention with where each comes from, and it changes them ("What a person changes of what is backed up"). A folder added inside a folder that is backed up already (the home, while the folders are the default) is in both
  until the person removes the outer one: the pane says so, in fixed words from the two paths, and offers to remove the
  outer folder; no request is new for it.
- **Not verified**: nothing of this has run on a Mac, and Atticus' behaviour rests on the operator's reading alone. What
  only a Mac shows: that `~/Library/Application Support/pledge` is where pledge's state lies there, that the patterns act
  on a snapshot's mount as they do on a directory (they are read against the mount's path, which the tests give a
  name with `[`, `]`, `{` and a space), and that `Library/Group Containers` and the other defaults take out what they
  are meant to.

### What a person changes of what is backed up

Built as the record [`what-the-mac-apps-gain-for-the-next-candidate`](../../doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md)
has it in point 2, for the sources, the excludes, the schedule and the retention, modelled and tested here, never run
on a Mac (the hand property `appsettings`). On a Mac only; elsewhere the requests are `unsupported`, `can`
has no `settings` and the topic `settings` is refused.

- **The sources** are the person's where `p-reserve.toml` declares none. The person's choice is kept in `choices.json` in
  preserve's state directory: 0600, written whole by the daemon only (atomically, synced), JSON read as the settings
  files are (a regular file of the person, no group or other write bit, at most 64 KiB, no key twice, no member that is
  not known). A file that cannot be used ends the daemon's start, as a configuration that cannot be used does. The order is:
  the sources `p-reserve.toml` declares (`from: "file"`, not changed over the socket); else the person's choice
  (`from: "person"`); else the source `home` (`from: "default"`). Every chosen source is a pair `<name>` to `site`, read
  from a snapshot as `required`. A change takes effect at once, without a restart: the next tick of the schedule and the
  next backup go by it; a job that runs goes on. The ledger's entries and the snapshots of a removed source stay.
- **The excludes** stay in `~/.backup_excludes`, the file the daemon reads before each backup. The daemon writes it on
  the app's behalf as the person's own file: atomically in the home, mode 0600, the lines as sent, one per line, so that
  a person who edits it by hand and the app work on one list. Without the file the default list applies. An excludes file
  of the person's that the daemon cannot use is shown as such (`refused`) and fails each backup, as above.
- **The bounds.** At most 32 sources, at least one. A source is a directory that exists when it is added and that the
  person's account can enter; its real path (links resolved) is what is kept, and it lies inside the person's home (the
  mayor's answer of 2026-12-18 to the record's question 2, named to the operator, who can object: not outside the home
  in this candidate), outside the
  always-left-out list (preserve's and pledge's state directories), and apart from every other source. While the sources
  are the default, the home it holds does not count as a source that a new one overlaps: otherwise nothing inside the home
  could be added, and the last source cannot be removed. The person then removes the home themselves, or keeps both.
  A name is `[a-z0-9][a-z0-9._-]{0,63}`. The excludes' text is at most 64 KiB, each line one that a backup takes.
- **The schedule** is the person's where `p-reserve.toml` has no `[schedule]`, kept in `choices.json` beside the
  sources: `every`, `max_age`, `idle_for` (seconds, 0 waits for no quiet moment) and `external_power`; the network and the
  target's answer stay asked as a Mac's default has them, and are not the person's. The order is the file's (`from:
  "file"`, not changed over the socket), else the person's (`person`), else the Mac's default (`default`, the schedule
  above). A change is taken at the next look of the schedule, without a restart, and a job that runs goes on. The
  bounds: `every` from 15 minutes to 24 hours; `max_age` from `every` to the site's `fresh_within` (the built-in 26
  hours where pledge gives none), so that a forced run comes before a pair is overdue; `idle_for` 0 to 30 minutes. What
  the site's limit is, is read from pledge's answer at each `status`, change and look of the schedule, and kept for
  that. Where a later bundle sets a limit below the person's `max_age`, the daemon goes by the limit (and `every` by
  `max_age` where that is shorter), keeps the person's values, and says `clamped: true`. A person's value is never
  changed by a lower limit; a higher one gives it back. No pause of the schedule is offered (the mayor's answer of
  2026-12-18 to the record's question 4, named to the operator, who can object).
- **The retention** is the person's only where neither the site nor the file sets one: the site's, from the bundle,
  binds (`from: "site"`, `site-binds`), else the file's `[site.retention]` (`file`, `set-in-file`), else the person's
  (`person`), else the preset Standard (`default`). The person's rules are kept in `choices.json` and are the site
  target's retention from the next prune on. The bounds: at least one rule, each a count from 1 to 100000 or
  `"unlimited"`, so a person may shorten the retention down to one snapshot (the mayor's answer of 2026-12-18 to the
  record's question 3, named to the operator, who can object: a site that cares sets `backup.retention`, which binds).
  `retention.preview {rules}` says how many snapshots a prune by those rules would forget and keep, as a dry run of the
  prune over the repository's snapshot list: it opens the repository as `snapshots` does, reads no contents, and its
  errors are those of `snapshots`.
- **Requests** (`doc/socket-protocol.md`): `sources.add {name, path, base}`, `sources.remove {name, base}`,
  `sources.reset {base}`, `excludes.set {lines, base}`, `excludes.reset {base}`, `schedule.set {every, max_age,
  idle_for, external_power, base}`, `schedule.reset {base}`, `retention.set {rules, base}`, `retention.reset {base}` and
  `retention.preview {rules}`. `base` is the `revision` of the part the front end saw; where it is not the present one
  the request is `refused` with the reason `changed` and the present `settings`. Where `p-reserve.toml` declares the
  part, the request is `refused` with `set-in-file`; where the site binds the retention, with `site-binds`; a value
  outside the bounds is `out-of-bounds` with the `member` (`every`, `max_age`, `idle_for`, `rules`). No request widens
  what a peer of the socket can do (the record's table), and none carries a value of the target.
- **What is told.** `status.settings` and the topic `settings` carry the whole of `{sources, excludes, schedule,
  retention, bounds}`: whoever made a change, a hand edit of `~/.backup_excludes` included, and a change of what pledge
  says of the site's limit or retention (at the next look). The daemon reads the file at each `status`, before each backup
  and at each look of the schedule, and sends the event where the settings differ from what it last reported.

### The daemon

`preserve serve [--config FILE] [--ledger FILE] [--socket-dir DIR]` runs the daemon of `doc/socket-protocol.md`.
Built: `hello` (with `can`), `status`, `health`, `targets`, `sources`, `jobs`, `job`, `subscribe`, `unsubscribe`,
`attach`, `cancel`, the jobs `backup`, `reprovision`, `restore`, `prune`, `check` and `verify`, `snapshots`, `ls` and
`read`, and `decline` (all after `cancel` only in a build with the engine; `can` says which, and `decline` exists on a
Mac only), and, on a Mac, `sources.add`, `sources.remove`, `sources.reset`, `excludes.set`, `excludes.reset`,
`schedule.set`, `schedule.reset`, `retention.set`, `retention.reset` and `retention.preview` with the topic `settings`
(`can` says `settings`; "What a person changes of what is backed up"). Not built, answered `unsupported` and absent
from `can`: `stat` and `find`. `target.from-site` is served on a Mac only ("Reading a repository"), as `can` says with
`target-from-site`. A finished job that stored or made nothing carries `cause` where there is one. On a Mac `status`
carries `file_access` ("Snapshots as the source on a Mac"). The configuration is read once at start.

- **On a Mac a launch agent.** The package installs
  `/Library/LaunchAgents/de.c-it-work.procession.preserve.serve.plist` (`mac/package/`): `/usr/local/bin/preserve
  serve` with no option, in every person's graphical session, started at the load and again by `launchd` after 10
  seconds when it ends by anything but a successful exit. It starts before a person wrote a configuration: where
  `--config` names none and the default file is not there, the daemon serves as an empty file gives ("A Mac without a
  settings file": the source `home`, its schedule and its retention, and the target `site`); a file that is there and refused ends it, as everywhere. After the file is written
  or changed the daemon is started again (`launchctl kickstart -k gui/$(id -u)/de.c-it-work.procession.preserve.serve`).
  Its standard output and error are not kept. Not run on a Mac.

- **Socket and peer.** `p-reserve.sock`, 0600, in a directory made 0700; an existing directory must be a directory
  of the daemon's user that no one else can enter, or the daemon does not start. Without `--socket-dir` it is
  `$XDG_RUNTIME_DIR/p-reserve` (Linux, a user), `/run/p-reserve` (Linux, root) or `~/Library/Application
  Support/p-reserve` (macOS). One daemon serves a directory: before it looks at the socket it takes the lock
  `p-reserve.sock.lock` beside it and holds it while it runs, so that of two that start at once the second fails. A
  socket that nobody answers on is replaced; one that answers is another daemon and the start fails. A peer is admitted by `p_ermit::peer` with `Policy::OwnUser` and by nothing else: no decision
  rests on a program's path or code signature, and no request names a target's values. On Linux a peer of that
  user can read what the daemon reads, and nothing is asked. On a Mac `ls`, `stat`, `find`, `read` and `restore`
  hand a peer what it could not read itself and wait for the person's yes (below), and so do `check` and `verify`,
  which read a repository back. On any other system there is no way to ask, so these answer `unsupported` and
  `browse`, `restore`, `check` and `verify` are left out of `can`. `snapshots`, which gives the
  configuration's paths and no file, is served everywhere.
- **The question** (macOS; the record `what-widens-on-preserves-socket`, point 3; `doc/socket-protocol.md`,
  "Questions"). One gate stands before every request that hands out or restores a repository's contents, and before
  `check` and `verify`; it names `stat` and `find` too, which are not built, so that building one cannot serve it
  without the question.
  The first such request of a connection waits while macOS asks for the device owner's authentication, with words
  that name what is asked, every declared target (the yes is the connection's, whichever it reads) and the peer's
  program as far as it could be read. The yes holds for that connection until it closes and at most 30 minutes, by
  the monotonic and the wall clock both, so that a Mac's sleep counts. One question is on the screen at a time;
  another connection's waits its turn. It closes `approved`, `declined` (a front end's `decline`, the person's
  Cancel, or macOS being unable to ask), `timed-out` after 60 seconds or `connection-closed`; the prompt is then
  taken off the screen. A no ends every request of that connection that was waiting by then with `refused` and the
  reason, so that requests sent ahead ask once. Nothing on the socket says yes. `status` lists the open question and
  the topic `questions` reports it. A `snapshots` sent behind a waiting request of the same connection waits with it.
  The seam is `mac/owner.m` (`LAContext`), linked into `preserve`; tested on Linux with the person faked, never
  compiled or run on a Mac.
- **Browsing.** `snapshots {target, cursor?, limit?}`, `ls {target, snapshot, path, cursor?, limit?}` and
  `read {target, snapshot, path, offset, length}`, from the repository the daemon holds open: opened at the first
  request that needs it, shared by every connection, closed when the last connection that has read it is gone. A
  connection's reads run one after another on a thread of their own and are dropped with it. A `path` is written
  as an answer writes names (`p_ermit::text`: a backslash doubled, `\u{a}`, `\x{ff}`), so that a front end hands a
  name back as it got it and reaches every name, those that are not UTF-8 included. A page holds at most 500
  records and is cut earlier where it would not fit a message; `next` is the cursor of the following page, and the
  cursor of `ls` keeps `latest` on the snapshot the first page was of. `read` gives at most 64 KiB, base64, with
  the file's `size`. A snapshot's record has `unreadable` only where the snapshot says a count above zero: the
  format does not tell "none" from "not counted". It has `files` and `bytes`, the engine's summary of what the snapshot
  holds, only where the snapshot has a summary (one of another program may have none). A read that fails while the repository's index files are not the
  ones loaded opens the repository again, once, and asks again ("Reading a repository"). After the first try
  to open it a target in `status` says `reachable`; the topic `targets` reports a target that was opened, closed
  or could not be reached.
- **Restore.** `restore {target, snapshot, paths, destination}` writes one path of a snapshot to this machine, as
  `preserve restore` does: a directory as the contents of `destination`, a file as the file `destination`. `paths`
  holds one path; more are `unsupported` with the reason `one-path` (how several would lie under one destination is
  not set), none is `bad-request`. Path and destination are written as a listing writes names, so that every name is
  reached; the destination is absolute, without `..`, and UTF-8. There is no way to ask for `overwrite`.
  - The order: the person's yes where one is needed, then the destination is looked at, then the job is accepted.
    Before the yes the daemon says nothing about what is there. A destination that is a file, a link or a directory
    that is not empty is `refused` with the reason `destination-exists`, and no job is made.
  - One restore writes at a time; the others wait as `queued` in the order they came, at most 8 unfinished, and one
    more is `busy` with the oldest. The engine looks at the destination again when the job's turn comes, so that two
    jobs for one place cannot both find it empty: the second fails. Another program that writes into a destination
    while a restore runs is not held off, as with the command line.
  - The job reads from the repository the daemon holds open for its readers, as one of them while it runs, and holds
    no repository against a writing job. It writes no marker and no ledger entry, and goes on without its connection.
    A repository whose index has changed is opened anew before anything is written; a restore that fails is not
    tried a second time.
  - The job has `kind` `restore`, its `target`, its outcome and, once `ok`, `files` and `bytes` of what was written;
    none while it runs. It names no path of the snapshot or of the disk: every client sees the jobs, with or without
    a yes. A path the snapshot has not, an unknown snapshot, or a restore that breaks off is the outcome `failed`
    (the words in the daemon's log), and what was written stays.
- **Jobs.** A `backup` names a declared `source` and `target` and is one job for that pair; a `reprovision`, `prune`,
  `check` or `verify` names a declared `target` ("Keeping a repository in order"). The answer says `accepted` and carries the job, and comes before the first event about it.
  The job writes its start marker, runs, records the pair in the ledger (a backup; a reprovision records none),
  removes the marker, and goes on if the connection that asked for it closes. At most one writing job holds a
  repository; a second is `busy` and names the holder. The ledger is read from its file at each record
  (`p_reserve_core::books::Books`, the one rule `run` and `reprovision` use too), so a one-shot `preserve run`
  beside the daemon does not lose its entries: whoever changes the ledger reads and saves it under one lock
  ("`preserve run` and `preserve reprovision`"). A job ends with
  an outcome (an `Outcome` name or `cancelled`), its counts and, for a backup, the snapshot; for a reprovision
  the member `repository` says `initialised` or `exists`.
- **Cancel.** Honoured while the job has not started the engine: nothing is stored, the ledger is not touched,
  the outcome is `cancelled`. The engine has no point to stop at inside a backup, so a cancel after it started
  leaves the job `cancelling` until the engine returns, then it ends with its real outcome, the ledger is
  updated and the job says `cancel_late`. Progress events are the job's changes of state; the engine reports no
  bytes while it runs. A restore honours a cancel while it waits and while the engine works out what to write, and
  is then `cancelled` with no file written (directories it had made stay). From the first byte of a file on the
  engine has no point to stop at: the restore ends with its real outcome and says `cancel_late`.
- **Events.** `seq` is one counter of the daemon, so a subscriber of fewer topics than the daemon has sees
  numbers that are not losses. An event carries the whole job, or the whole health of the pair (`pair`) or of the
  target (`target`) after its ledger entry is saved. `status` reads the ledger while the daemon's one lock is held, so the `seq` in it
  never covers an event whose entry it lacks.
- **Limits.** One question at a time; one restore writing and 8 unfinished; 64 connections; 32 reads waiting per
  connection; 8 subscriptions per connection; the last 100
  finished jobs; 256 messages queued
  per connection, after which the client is dropped (it is right again at its next `status`); a line left
  unfinished for 30 s, or an answer not read for 10 s, drops the client; a request over 64 KiB ends the
  connection after `too-large`.
- **Start and stop.** At start the markers of jobs that began and never ended are recorded as `interrupted`,
  before anything is served. SIGTERM or SIGINT ends the daemon at once and removes the socket: the jobs that ran
  leave their markers, and the next start records them. Exit 0 after a signal, 3 where it could not start, 4
  usage.

### Keeping a repository in order

`preserve prune`, `preserve check` and `preserve verify` work like the writing verbs: no daemon, the password
only from the target's `password_file`. A Mac prunes its own repository; the account can write and delete, and
what stands against a Mac that is taken over is the provider's snapshots of the repository, not this program.

A `[[target]]` may carry two tables:

```toml
[target.retention]       # at least one rule, none of them 0
keep_last = 3            # the newest N snapshots
keep_daily = 7           # also keep_hourly, keep_weekly, keep_monthly, keep_yearly
keep_within_days = 30    # every snapshot within N days of the newest
keep_within = "1y6m"     # the same as a duration, as restic writes it; not both (below)
keep_monthly = "unlimited"  # a rule takes a number of at least 1, or "unlimited": every one of its kind
[target.prune]
max_repack = "50G"       # the most one prune repacks (below)
[target.check]
read_groups = 12         # split the data into N parts; each check reads one
```

- `prune <target> [--dry-run]` forgets what the policy does not keep, then prunes what no snapshot uses. A rule of
  `"unlimited"` keeps every snapshot of its kind (restic's word; rustic's -1): `keep_last = "unlimited"` keeps every
  snapshot (Atticus' preset "Keep everything"), so that the prune forgets nothing and still removes what no snapshot uses.
  `keep_within` is a duration in restic's form, `^([0-9]+y)?([0-9]+m)?([0-9]+d)?([0-9]+h)?$`: years, months, days and
  hours in this order, each at most once, at least one, the total above 0 (`"30d"`, `"1y6m"`, `"2d12h"`); it is
  counted as restic counts it: from the newest snapshot of a tree back by the years and months, where a day the
  shorter month does not have falls into the next month (a month before 31 March is 2 March), then by the days and
  hours, and a snapshot is kept if it is after that moment (measured against restic 0.18.0's `forget --dry-run`:
  1 month from 31 March, from 29 February, a year, 2 days 12 hours, with and without `keep_monthly = "unlimited"`,
  the same set each time). The engine's own `keep_within` adds the span to each snapshot and clamps to the end of a
  shorter month, which forgets a snapshot 29 days old for a month counted from 29 February; it is not used. Refused,
  as restic misreads each of them: a space, a repeated unit, units out of order (restic takes `3h7d` as `7d3h`),
  upper case, a decimal, `w`, a bare number, an empty text, a total of 0 (restic takes it as no rule), and
  `"unlimited"` (restic has none; `keep_within_days = "unlimited"` and `keep_last = "unlimited"` say it). The span is
  written once: `keep_within` and `keep_within_days` together are refused, and `keep_within_days` stays as it was (a
  settings file of a Mac and pledge's bundle carry it). `keep_within` is read in the file's `[target.retention]` and
  `[site.retention]`; the site's bundle does not carry it.
  `[target.prune]` (not on a Mac's `[site]`) holds what bounds the work of a prune beside what it keeps. `max_repack` is
  restic's `--max-repack-size`: the most bytes of packs one prune repacks, the rest is left to a later prune, so
  `reclaimable_bytes` can be less than without it. It is digits with an optional `k`, `m`, `g` or `t` in either case
  (powers of 1024), as a string or a whole number of bytes, at least 1; refused are a decimal, `GiB`, a percentage, 0
  and `"unlimited"` (restic refuses each). Without it the engine's own bound stands, 10 % of the repository's size
  (restic's has none), and there is no way to say "no bound". Not shown: that a bound changes what a prune repacks; a
  prune with `max_repack` runs through and `restic check` finds the repository sound.
  On a Mac the retention is the site's, from the bundle, which binds, or else the file's `[site.retention]`, or else the
  preset Standard ("A Mac without a settings file"). The
  rules apply to each tree on its own (the snapshots of one host and path), and the newest snapshot of a tree is
  always kept. A target without `[target.retention]` (on a Mac `[site.retention]`) is refused, and so is a rule set
  to 0: nothing is forgotten without a policy. A repository deletes in two steps: what a prune finds unused is marked, and a later prune,
  a day on, removes it, so `reclaimable_bytes` is what this prune found, not what has left the disk. A dry run
  names the snapshots it would forget and writes nothing, not even a start marker, and records nothing. Otherwise
  the job takes a start marker with the target's pairs and ends it with the job, like `reprovision`, and records how
  it ended for the target (below). Exit 0 done, 3 failed, 4 usage. `--format json` gives one `prune`
  record: `target`, `dry_run`, `forgotten` (ids), `kept`, `reclaimable_bytes`.
- `check <target>` checks the structure of the repository, and with `read_groups = N` also reads one of its N
  parts back and checks it against its hashes. The part moves on every 30 days, so N checks 30 days apart read the
  whole repository; without `read_groups` only the structure is checked. A repository that is not sound is exit 3,
  with the engine's findings on stderr in text output (never in JSON); a warning is shown and does not change the
  exit code. Same start marker, and a record for the target. `--format json` gives one `check` record: `target`, `sound`,
  `errors`, `warnings` and `read_subset` (`[n, m]` or `null`). `--metrics <file> --backup <name>` also writes the four
  families fundament's rule reads ("On a host").
- `verify` is the restore test of every declared pair. Of a tree it takes the latest snapshot of the source in the
  target, picks one regular file of it (a size of up to 64 MiB; the pick moves with the day) and compares the SHA-256 of
  what the repository gives back with that of the file in the source. The file is read out of the snapshot into
  a hash and never written to a disk, so the test leaves nothing behind. A tree is read live, so a file edited
  since the backup (its size or modification time no longer those of the snapshot) is not compared and the next
  candidate is tried, at most 20; if none can be compared the pair is `skipped`, which is not a pass. A file
  that matches in size and time and not in content, a snapshot that cannot be read back, and no snapshot of the
  source are `failed`. A dump source is tested by its own command instead, and `--register` writes the run down
  ("On a host" below).
  Exit 0 every pair verified, 1 no pair failed and some could not be tested, 3 a pair
  failed or the register's line or the ledger could not be written, 4 usage. `verify` takes `--ledger` as the other
  verbs do. `--format json` gives one `verify` record with `result` and per pair `source`, `target`,
  `result` (`verified`, `skipped`, `failed`) and, for a verified one, `snapshot`, `path` and `bytes`.

On macOS `check` and `verify` can show names from a repository (a finding of a damaged one, the file read back),
so they ask for the device owner's yes before they open one, as `ls` does ("Reading a repository"; ADR
`on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`): one question a run, before pledge is asked, a
password read or a lock taken. Without the yes the verb ends `not-run`, opens nothing, and `verify` writes no line
into the register. `prune` asks nothing. Linux asks nothing: a host's units run both unattended. Tested on Linux
with the person faked, not run on a Mac. What the daemon runs by itself asks nothing (the same ADR).

**What is recorded.** The ledger file holds, per target and job (`prune`, `check`, `verify`), when the last one was
recorded, when the last one succeeded, and its result: `ok`, `failed` or `skipped` (it did not run, or proved
nothing), with a cause where it is not `ok`. The families are `<prefix>backup_maintenance_last_run_timestamp_seconds`,
`..._last_success_timestamp_seconds` and `..._last_result{result,cause}`, labelled `target` and `job`; nothing of
fundament reads them, and they are not the `backup_check_*` families of `check --metrics`. A skipped one does not
replace a failed one. The command line and the daemon record by one rule; a verb that ends before it has its target to
look at (usage, no retention, no yes, a lock not had) records nothing. The restore test of a target is one record over
its pairs: `failed` where a pair failed, else `skipped` where one proved nothing, with the first such pair's cause. A
prune or check that began and never ended (its start marker) is that job's `failed` with `interrupted`, beside what
the marker says of the target's pairs. A cause is a word of a fixed list and never the engine's text or a path
(`p_reserve_core::maintenance`): `interrupted`, `check-failed`, `not-sound`, `no-snapshot`, `mismatch`, `unreadable`,
`nothing-to-compare`, `source-changed`, `no-test`, a hold of the schedule, a ledger cause or an outcome.

**The daemon's jobs.** `prune {target}`, `check {target}` and `verify {target}` are jobs that hold the target's
repository as a writing job does (a second is `busy`); a prune and a check write their start marker, a restore test
none. One `verify` job tests every declared pair of its target, so it is not one pair as a job of `backup` is. A target
without a retention refuses `prune` (`refused`, `no-retention`), one without a declared pair `verify` (`no-pair`). A
finished job carries `outcome` (`ok`, `failed` or an outcome name; `not-run` where it was skipped), `cause`, and for a
prune that ran `forgotten` and `kept`, for a check `errors` and `warnings`, for a restore test `result` (`verified`,
`skipped`, `failed`): counts and words, no path, no finding. The daemon's log has the same words. A cancel is honoured
until the engine starts.

**After a scheduled backup** that stored a snapshot, the daemon runs for its target, one after the other and each a
job of its own: the check where it is due, the prune where the target has a retention, the restore test where it is
due and the target has a pair. A check and a restore test are due 30 days after their last success, a prune 24 hours
after its last (Atticus: at most every 24 hours, where the backups come every 45 minutes), and each at once where none is
on record, the last one failed or was only skipped; a person's success counts. Before each of them the
schedule's network, power and target gates are asked again, not the quiet moment; a held job is `skipped` with the
hold as its cause, and holds nothing else. **While the target's last check is failed, an interrupted one included, the
daemon does not prune**: the prune is `skipped` with `check-failed`. A person's prune is not held; the warning in
`health` is what keeps the repository's growth from going unseen. What failed or was skipped is tried again after the
next scheduled backup that stores, not before. A cancel of one of these jobs, or of the backup, ends the sequence. A
requested backup is followed by nothing, and without `[schedule]` nothing runs by itself (a Mac has one by default).

Not built (for a host, the keys are fixed in "On a host: the contract with fundament" below): a lock
that keeps two runs of one ledger apart (the daemon takes no `lock_file`), a deadline per pair of a tree or a dump (a dataset has one), an exclude list on a
host (a Mac's is built), a restore test of a source that is an APFS snapshot (the file is then compared with the snapshot, not with a tree that is
read live).

### The schedule

`preserve serve` keeps a schedule for the declared pairs where the configuration has a `[schedule]`, in a build with
the engine; `can` then lists `schedule`. Without the table a host keeps none, and goes on running `preserve run`
from a systemd timer; a Mac keeps the schedule of "A Mac without a settings file" (every 45 minutes, a quiet moment of
3 minutes, forced from 90, network and target asked, power not). Tested on Linux with the platform seams faked; nothing of it has run on a Mac.

| Key | Meaning | Left out |
|---|---|---|
| `every` | a pair is due this long after its last snapshot; at least a minute | a day (a Mac: 45 minutes) |
| `max_age` | past this age of the last snapshot a quiet moment is not waited for; not below `every` | twice `every` (a Mac: 90 minutes) |
| `idle_for` | the quiet moment: no input for this long | none is waited for (a Mac: 3 minutes) |
| `external_power` | `true`: run only on external power | not asked |
| `network` | `true`: run only with a network | not asked (a Mac: asked) |
| `reachable` | `true`: run only when the target answers | not asked (a Mac: asked) |

The column is the default of a file that has a `[schedule]` without the key; a Mac's own values apply only where the
file has no `[schedule]` at all.

- **Due** (`p_reserve_core::schedule`). A pair is due when its last snapshot is `every` old, when it has none, and
  when that snapshot is dated after now (a clock that was set back). A run that stored nothing, failed or
  cancelled, is not repeated for an hour.
- **Quiet moment and maximum age.** A due run waits for the quiet moment until the last snapshot is `max_age` old;
  from then it is forced. A pair that never had a snapshot is forced from the start.
- **Gates.** Network, power and the target hold a run, forced or not. Every gate defaults to defer on ambiguous
  input: a seam that cannot tell holds the run as a "no" does. The target gate asks only whether a directory is
  there or a server takes a TCP connection (a directory, `[target.sftp]` at its host and port, `opendal:sftp` with
  an `endpoint`, a `rest:` URL); a target of another form is refused at load where `reachable` is set, since no run
  to it could ever start. A name that does not resolve is "cannot tell". On a Mac the host and port are those of
  pledge's answer, asked each time; without an answer it cannot tell.
- **Deferred.** A held run is `deferred` and is looked at again within a minute. The ledger says `deferred` where it
  said `ok` or nothing, and starts the grace period of a pair that never succeeded; a failure or an `incomplete`
  stays, so that waiting lifts no warning, and the time of the last attempt does not move. A backup of the pair
  that runs, the daemon's or a `preserve run` beside it (seen by its start marker), counts as its run; another
  writing job of the daemon on the repository defers it (`busy`), the jobs that follow a backup included ("Keeping a
  repository in order").
- **When it looks.** At start, once a minute and after each job.
- **What a front end reads.** `status` has `schedule`: `every` and `max_age` in seconds and per pair `state`
  (`later` with `next`, `running`, or `deferred` with `holds`). The holds are `offline`, `network-unknown`,
  `on-battery`, `power-unknown`, `target-unreachable`, `target-unknown`, `not-idle`, `idle-unknown`, `busy`. The
  topic `schedule` carries the whole object when it changes, and the daemon's log has a line for each pair that
  changes.
- **Seams** (`p_reserve_core::platform`). On macOS: the idle time from `ioreg`, the power source from `pmset`, the
  network from `scutil --nwi`, each at its fixed path, with no environment, and its output read strictly. Written
  from the commands' output as documented and commonly seen, not captured or run on a Mac. On Linux none is built:
  a `[schedule]` with `idle_for`, `external_power` or `network` stops the daemon at start.

Not built, what Atticus' scheduling rule asks beyond the keys above (read from the operator's quote of it, not from its
source; each is a gap, not a question):

- **The person's activity.** Atticus runs opportunistically only if the person was active at least 10 minutes since the
  last backup. preserve reads the idle time now and not since the last snapshot. It would take a count, per pair and
  since its last snapshot, of the minutes at a tick whose idle time is under a minute, a key `active_for` that holds a
  quiet run until it is reached (never a forced one) with a new hold word `not-active`, and the count in the daemon's
  memory (after a restart it counts from zero, and the forced run at `max_age` is the bound). Small, in
  `p_reserve_core::schedule` and the daemon's tick; the hold word is a change to the socket's list of holds. Until
  then an awake Mac that nobody uses backs up every 45 minutes once idle, where Atticus would wait to 90: more
  snapshots of nothing new, each a walk of the home.
- **A tick at a wake.** Atticus adds one tick when the Mac wakes from idle sleep. preserve knows no wake event: the next
  minute tick comes when the process runs again. It would take a comparison of the wall clock with the monotonic clock at
  each tick (a jump is a wake) or IOKit's power notification in the seam. Whether Atticus also holds the Mac awake
  during a backup is not known; preserve holds no assertion, so a job the Mac sleeps through may lose its SFTP
  connection, fail and wait an hour. `/usr/bin/caffeinate -i -w <pid>` for the life of a job would hold idle sleep off
  by a command, as the seam's other reads are.
- **Power.** What Atticus' power gate asks (external power, a battery level) is not known. preserve knows external power or
  not, from the first line of `pmset -g batt`; a battery level would be the percentage in the same output.

To come, in the order of "Order of work":

- Sources: snapshot (through a platform seam).

### On a host: the contract with fundament

Decided on 2026-12-07 ([the ADR](../../doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md)): on a Linux
host preserve's one-shot verbs replace restic and fundament's kit for every restic target. fundament keeps the
schedule, the units, sanoid, `zfs_send`, the quota probe and the collectors; a host whose entries have a
`zpool_class` target keeps `fundament-backup` for `zfs_send` alone. Of this section `[target.sftp]`, `lock_file`,
`--lock-wait`, `[source.dump]` in `run`, `reprovision` and `verify`, `--register`, `[source.zfs]` in `run` and
`verify`, `.backup_excludes` on a host, the upload window and `writer` are built (tested on Linux against a model of ZFS,
not on a host) and nothing else; the other keys below are fixed so that fundament can render them before they
are.

- **What fundament calls.** One configuration file per entry, `/etc/fundament/backup/<entry>.toml`, owned by
  root, 0644, no secret in it; so "every pair of the file" is the entry, and preserve gets no entry argument.
  The units run `preserve run`, `prune`, `check` and `verify` with `--config <file>`, `run` also with
  `--ledger <textfile dir>/fundament_backup_<entry>.prom`, `check` also with
  `--metrics <textfile dir>/fundament_backup_check_<entry>.prom --backup <entry>`; `metric_prefix = "fundament_"`
  keeps the three families' names. At converge the role runs `preserve reprovision <target> --config <file> --format json` for every
  entry (the file names the target, and as `ledger` the textfile `run` writes), shows exit 0 with `repository`
  `unknown` as no change with a warning that names the entry and the target, and, after a seed, runs
  `preserve snapshots <target>`, whose output stays empty for an empty repository. Exit codes stay what the units
  read: 0 done, nonzero failed, 75 a lock not had. Everything runs as root, no `[schedule]` is rendered and no
  `preserve serve` is started on a host.
- **What stays as it is.** The key, password and `known_hosts` files, their owners, modes and delivery; the
  register file, its exporter, the hand legs and the alerts; the textfile directory. Only the program that reads
  them changes.

The keys a host needs, each with the piece of the ADR's section 8 that builds it:

```toml
[[source]]
name = "chat"
[source.dump]                 # instead of `path`: a source is a tree, a dump or a dataset (`[source.zfs]`, below)
command = ["fundament-zulip-dump"]
directory = true              # false: the command's standard output is the dump
path = "/var/lib/fundament/dumps/chat.dump"
guard = "/var/lib/fundament/restore/chat.initialized"
stop = ["fundament-zulip-guard"]
load = ["fundament-zulip-load"]
staging = "/var/lib/fundament/restore/chat.staging"
verify = ["pg_restore", "--list", "{path}/zulip-backup/database"]
scratch = "/var/lib/fundament/restore/chat.verify"

[[target]]
name = "chat"
password_file = "/etc/fundament/backup/chat.password"
lock_file = "/run/backup-repo-chat.lock"
upload_limit_kib = 512        # KiB a second a backup uploads inside the hours below; both keys or neither
upload_limit_hours = "8-22"   # the local hours 8 up to 22; a `[target.sftp]` only
writer = true                 # false: this machine reads the repository and never writes it; true when left out
[target.sftp]                 # instead of `repository`
host = "<the provider's host>"
port = 22                     # 22 when left out
user = "chat"
path = "chat"                 # absolute, or relative to the account's home
known_hosts = "/etc/fundament/backup/known_hosts"
identity = "/etc/fundament/backup/chat.key"
```

- **`[target.sftp]`** (P1, built: "Reading a repository" above). Every verb that opens a repository opens such a target through
  `p_reserve_core::sftp::SftpBackend` (above, "Repositories and restic"): `ssh` at its fixed path, the pinned
  `known_hosts` as the only host keys, the key file as the one identity. A target has `repository` or
  `[target.sftp]`, never both. A relative `path` is run against a local OpenSSH `sshd` only, not against a
  provider. On macOS a `[[target]]` stays refused.
- **`lock_file`** (P2), an absolute path per target, and **`--lock-wait <seconds>`** on every verb that opens a
  repository (left out: the lock is tried once). The verb holds an exclusive `flock` on the file for its whole
  life and writes its holder into the file while it holds it, truncating it on release, as fundament's locks do,
  so that either program can name the other where they share a lock file (the dataset group lock, P9). A lock
  not had within the wait ends the verb with the outcome `locked` and exit 75, the holder named on stderr; in
  `run` a pair that did not get its target's lock is recorded `locked` in the ledger and keeps its last success,
  and `run` exits 75 where every pair that stored nothing is `locked`. The daemon's jobs do not take it.
  Built so (`p_reserve_core::lock`): the holder's line is `preserve <verb> pid <number>`; a target without
  `lock_file` is not locked, whatever `--lock-wait` says; `run` and `verify` take the locks of all their targets
  before the first pair, one after the other in the order of the files' paths, each with the whole wait, and a
  `verify` that does not get one of them tests nothing; targets that name one file share one lock; `prune
  --dry-run` and the reading verbs lock like the others; a lock file that cannot be opened, is a symlink or is no
  regular file is `not-run` and is not written to. `--format json` gives the usual `error` record with the outcome
  `locked` (a `run` gives its `run` record), and the holder goes to stderr in both formats.
- **`[source.dump]`** (P3, built). `run` of a dump source: without its `guard` file the pair fails and nothing is
  dumped (an instance never restored or bootstrapped is not backed up). Otherwise the parent of `path` is made
  0700 (one that is there keeps its mode), a dump left from before is removed, and the command runs with umask
  077: with `directory = true` it gets `path` as its last argument and makes that directory; with `false`, or the
  key left out, its standard output is written to `path`. A command that fails, or ends well and leaves no file,
  an empty one or an empty directory, fails the pair and what it left is removed. The dump is stored under its
  own path, tagged with the source's name, and removed once stored; one that could not be stored stays until the
  next run removes it. The repository is opened before anything is dumped, so that nothing is dumped for one
  that cannot be opened, and again to store it. The command's standard error, and in the directory form its
  standard output, go to preserve's standard error as they are. Two jobs of one source would write one path: each
  holds an exclusive `flock` on the guard file from the dump to its removal, and the second waits.
  Commands are argument lists and never a shell line; they run as the user preserve runs as, which is why the
  configuration's owner rule above holds them. A dump source takes no `snapshot` key. Refused at load: a command
  that does not begin with a program, a path that is not absolute or has `..`, a `path` directly in `/`, a `guard`
  at or inside `path`, two dump sources whose paths are equal or one inside the other, a `staging` or `scratch`
  directly in `/`, a `guard` of any dump source at or inside a `staging` or `scratch`, and a `scratch` of one that
  is a `path` or `staging` of any, or holds one or lies in one. On macOS every `[source.dump]` is refused at load:
  a source there is a snapshot, and a command from the file would run with what macOS grants preserve (ADR
  `on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`).
- **`reprovision` of a dump source** (P4), for each dump source paired with the target, as fundament's kit does
  it today: the instance is fresh when its `guard` is absent. A fresh instance on a repository that holds a
  snapshot of the source gets `latest` of it restored into `staging` (removed first, made 0700), then `stop`
  runs, then `load` with `staging` as its last argument, then the guard is made and `staging` removed. A fresh
  instance on a repository proven absent, or one holding no snapshot of the source, bootstraps: the guard is made
  and nothing is restored. "Could not tell" is never empty: a fresh instance whose repository cannot be looked at
  fails and makes nothing. An instance whose guard is there and whose repository holds no snapshot of the source
  is a seed: the role backs it up at once. The JSON record keeps `repository` (`initialised` or `exists`) and
  gains `dumps`, one entry per dump source with `source`, `state` (`restored`, `bootstrapped` or `kept`) and
  `seed` (true or false).
  An instance whose guard is there, on a repository that cannot be looked at, passes with exit 0 and nothing
  changed (the mayor, 2026-12-07, as the kit does): nothing is decided on an unknown state, and an unreachable
  provider does not stop the converge of a running service.
  Built so (`p_reserve_core::instance`): a snapshot of a source is one tagged with its name, whatever host made it,
  and `latest` is the newest of those. A dump that is a directory is restored as the contents of `staging`, one that
  is a file as a file of its name in `staging`. `stop` may be left out; a restore that is due without `load` and
  `staging` is refused before anything is done, as `not-run`. `stop` and `load` run in preserve's environment and
  umask, their standard output going to its standard error, and neither has a deadline. The guard is made 0600, and
  a directory made for it or above `staging` 0700. A restore, `stop` or `load` that fails leaves the instance fresh
  and `staging` as it is until the next try removes it.
  "Cannot be looked at" is: the server or the repository's directory gave no answer, and for a repository whose
  config is there, it could not be opened (a wrong password included) or its snapshots not listed. `repository` is
  then `unknown` in the first case and `exists` in the second, every instance `kept` with `seed` false, and stderr
  says why. It passes only where the target has a declared pair and every declared pair of it is established
  (`adr/a-tree-that-has-backed-up-passes-a-reprovision-that-cannot-look.md`): a dump source by its guard, a tree by a
  last success (an `ok` or `incomplete` run) in the ledger the verb uses (`--ledger`, else the file's `ledger`, else
  the default). Otherwise it fails, and stderr also names each pair that is not established. A ledger that is gone
  holds no success; one that cannot be read fails the verb before the repository is looked at. A config lost beside
  surviving files, a directory that holds something else, a refused option or password file and an initialisation
  that failed fail whatever the guards and the ledger say. A guard path that holds no regular file fails. The
  daemon's reprovision job makes the repository only.
- **`verify` of a dump source** (P5): the newest snapshot of the source is restored into `scratch` (removed
  first, made 0700, removed afterwards), `{path}` in each argument of `verify` becomes the restored dump's path,
  and the command's exit 0 makes the pair `verified`, anything else `failed`; no snapshot of the source is
  `failed`. A dump source without `verify` and `scratch` is `skipped`, which is not a pass.
  Built so (`p_reserve_core::verify`): the newest snapshot is found as `reprovision` finds it and restored as into
  `staging`, so `{path}` is `scratch` itself for a dump that is a directory and the file in it for one that is a
  file. A source with only one of `verify` and `scratch` is `skipped` too. The command's standard error goes to
  preserve's, its standard output is discarded, it runs in preserve's environment and umask and has no deadline.
  A directory made above `scratch` is 0700. A `scratch` that cannot be removed afterwards is said on stderr and
  does not change the verdict; a run that is killed leaves it until the next one removes it. Two runs of one
  source at once are kept apart by the target's `lock_file` only. A verified dump's `path` is the one it is
  stored under and `bytes` what was restored.
- **`--register <file>`** on `verify` (P5, option R1 of the ADR): one line per run is appended, in fundament's
  format: `<date> | auto: <how> out of <target> | <n>s | ok|fail | <notes>`, the local date as `YYYY-MM-DD`,
  `<how>` `restored and listed` for a dump and `sha256 round-trip` for a tree, `<n>` the seconds the run took (at
  least 1), `ok` where some pair was verified and none failed, `<notes>` `<v> verified, <f> failed, <s> skipped`
  with ` - nothing was verified` where none was and ` - <source>: <why>` for each failure. One line, no line
  break inside it, every string through `p_ermit::text`. Running the exporter after it stays fundament's.
  Built so (`p_reserve_core::register`): `<target>` is `restic:<name>`, the words fundament's kit writes there,
  and every target of the pairs, separated by commas, where they have several; `<how>` names both where a file has
  dumps and trees. The file is made where it is not there, and a last line without its break is ended first. A run
  that tests nothing (a lock not had, a configuration that does not load or declares no pair) writes no line; one
  whose repository cannot be opened writes `fail` with why. A line that cannot be written is said on stderr and
  ends the run with exit 3.
- **`[source.zfs]`** (P9, built), instead of `path` and `[source.dump]`: one dataset of a host, read from its newest
  snapshot.
  ```toml
  [[source]]
  name = "dpool-home"           # a plain word: a dataset's "/" is not one, so fundament derives the name
  [source.zfs]
  dataset = "dpool/home"        # required
  mount_root = "/mnt/restic-snap"   # left out: this, the kit's, so that its parent is found
  group_lock = "/run/backup-offsite.lock"   # shared with zfs_send; left out: no group lock
  deadline = 14400              # whole seconds the backup of this dataset may take; left out: none
  ```
  `run` of a dataset source, as fundament's kit does it: the repository is opened, then under the group lock the
  newest snapshot of the dataset itself is found (`zfs list -H -t snapshot -o name -s creation -d 1`), mounted
  read-only at `<mount_root>/<dataset>` (`mount -t zfs -o ro`), stored under that path with the tags `<dataset>` and
  `snap:<name>` (the name after the `@`), and unmounted. The path and the host are what the kit's restic used, so that
  the first backup after a switch finds the kit's last snapshot as its parent. A `zfs` that does not answer, a
  dataset with no snapshot, a mount that did not take and a store that ended in anything but a snapshot fail the pair
  (`failed`); the next dataset is still tried. The programs are `/usr/sbin/zfs`, `/usr/bin/mount` and
  `/usr/bin/umount`, each under 60 s, and there is no key for them (the kit has none either); a test stands in for
  them through `p_reserve_core::zfs::Zfs`. `[source.zfs]` takes no `snapshot` key and is refused on a Mac.
  **The group lock** is a file preserve and `zfs_send` both take with `flock`; preserve takes it per dataset, from
  the choice of the snapshot to its unmount, and gives it up between two datasets with a pause of 2 s, so that the
  other taker is woken and gets it. It waits for `--lock-wait` and writes `preserve run pid <number>` as the holder.
  A lock not had is the pair's outcome `locked` with the holder named on stderr, and `run` exits 75 where every pair
  that stored nothing is `locked`, as for a target's lock. After one dataset of a lock file was not had within the
  wait, the later datasets of that file try it once without waiting (the kit ended the whole run there). A
  `group_lock` is not a target's `lock_file`: one program holds a lock file once.
  **A stale mount.** At the start of `run` every mount at or below the mount point of this file's own datasets is
  unmounted, deepest first (the kit unmounted everything below `mount_root`, which would take a live mount of another
  entry's run): a run that was killed leaves its snapshot mounted. A mount that stays (it is in use) is said on stderr,
  and the pair of its dataset fails that run: mounting over it would hide it.
  **The deadline** bounds the store, not the `zfs` and `mount` commands. The engine runs in this process and cannot be
  stopped from outside, so a pair with a `deadline` stores in a child process of its own (`preserve __store <file>
  <source> <target>`, the snapshot's name on its standard input, one JSON line on its standard output), started in a
  process group of its own; at the deadline the group is killed (the `ssh` of an SFTP target is a grandchild), the
  pair fails with the word `deadline` on stderr, the snapshot is unmounted, and the run goes on. The child is no part
  of the contract: it refuses to run at a terminal and with a snapshot that is not the dataset's. A pair without a
  `deadline` stores in the process. The kit's `dataset_timeout` also bounds trees and dumps; P9 builds the deadline for
  datasets only.
  **`verify`** of a dataset takes the datasets in turn by quarter: of the dataset pairs verified, sorted by dataset,
  `verify_datasets` (a top-level key, at least 1, 1 where left out) are tested, starting at `(year * 4 + (month - 1) /
  3)` modulo their number on the local date, so that no state is kept and every dataset is tested within as many
  quarters as there are datasets per `verify_datasets`; where they are no more than that, each is tested once. Trees
  and dumps are tested every time. A dataset is compared with the snapshot it was read from: the newest snapshot of
  the repository tagged with the dataset names it by its `snap:` tag; the first regular file of 1 B to 64 MiB under
  `<mountpoint>/.zfs/snapshot/<name>` (`zfs get -H -o value mountpoint`; the files of a directory before its
  subdirectories, in the order of the names; at most 20 000 files looked at) is read back out of the repository and
  compared by SHA-256, nothing is written to a disk. `skipped` (never a pass): the stored snapshot has no `snap:` tag,
  the dataset has no mount point or the snapshot is gone from the host, no file of that size is found. `failed`: the
  repository holds no snapshot of it, a `zfs` that does not answer, a file that cannot be read back, a difference. The
  register's `<how>` is `sha256 round-trip` once where a file has datasets and trees both. The kit's skip for a file
  that is absent from the backup because the dataset has a `.backup_excludes` is not skipped: see "`.backup_excludes` on a
  host" below.
  Refused at load: a dataset that is not parts of letters, digits and `_ . : -` joined by `/` (no `@`, no `#`, no
  empty part), a `mount_root` that is not absolute, has `..` or is `/`, a `mount_root` that differs between the
  sources of one file (a run releases what is mounted below its own datasets), two sources of one dataset, a
  `deadline` of 0, a `snapshot` key, `verify_datasets` of 0.
  **A dataset no source names.** The kit lists the descendants of a root dataset at every run; preserve is given each
  dataset by name and fundament renders them, so a dataset made between two converges has no source and no pair, and
  no freshness alert names the gap. The mayor's decision of 2026-12-18 is a guard in `run`: after every declared
  source is backed up, `zfs list -H -o name -r -d 1` of each dataset source lists the datasets directly below it, and
  one that no dataset source of the file names ends the run `failed` and is named on stderr, one line each. The
  declared sources are backed up all the same. Decided by the mayor on 2026-12-18 as the working out of that
  decision: exit 3, as a failed pair; the `run` record in JSON has `outcome` `failed` and a member `undeclared` with
  the names (left out where there are none) and its `pairs` as they are; no ledger entry is written for such a dataset
  (it has no pair, and a pair would invent a name), so the declared pairs keep what they stored; a listing that does
  not answer fails the run the same way and says which dataset it was, and undoes nothing; a dataset counts only where
  no dataset source of the file names it, and only the datasets directly below a source are listed, so a child has to
  be declared before its own children are looked at; the listing runs once per dataset source, after the last pair
  and outside the group lock.
- **`check --metrics <file> --backup <name>`** (P7, built; not in the set dai step one needs): the four families the
  rule `BackupCheckCompleted` reads, `<prefix>backup_check_last_run_timestamp_seconds`, `..._last_success`,
  `..._duration_seconds` and `..._errors`, with the labels `backup` and `target`, written atomically, 0644 whatever
  the umask (a temporary file beside it, synced, renamed), the prefix the configuration's `metric_prefix`
  (`fundament_` in a host's file). The file holds these four families, one sample each, and nothing else (the
  kit's `check_metrics`, fundament `kit/backup_engines/verify.py:76-108`): the time is the whole second the check
  ended, `last_success` 1 for sound and 0 for not, the duration whole seconds from after the lock to the end, and
  `errors` the error findings of the engine (a warning is not one). `target` is the target's name, as in the ledger
  (the record's names: `restic:<repo>` becomes `<repo>`), and `backup` is the entry's, given by `--backup <name>`
  (a plain word) because no key of the file holds it: fundament derives it for the file name
  `fundament_backup_check_<entry>.prom` and the unit line (decided by the mayor on 2026-12-18, as `--register` was;
  the record's Corrections). Either flag without the other is a usage error (exit 4).
  A check that fails writes them too: not sound, and a check that could not begin for a target the configuration
  declares (the password file unreadable, the repository not opened) with `last_success` 0 and one error; the
  rule announces it as a failed check. A verb that ends before it has its target to look at (usage, a lock not
  had, no yes on a Mac, an unknown target, a configuration refused) writes no file, the rule that holds for the
  ledger, so the last file stays the last check that happened. A file that cannot be written is said on stderr and
  ends the verb with exit 3, as the register's line does; the check's own result is in the ledger by then. Not
  proven here: the rule and the exporter reading the file on a real host, and `backup` and the file's name as
  fundament will render them (F2).
- **`.backup_excludes` on a host** (P10, built; no key). A tree source or a dataset source of a host (any system but a
  Mac) leaves out what the file `.backup_excludes` in its own root names: the tree's path, or for a dataset the snapshot's
  mount (the frozen file, as the kit reads `<mount>/.backup_excludes`). It is read anew at each backup. No file leaves out
  nothing; there is no default list and no always list on a host, and a dump source has no such file. The patterns are a
  Mac's (`p_reserve_core::leave_out`, "A Mac without a settings file": one per line, `#` and empty lines skipped, `!`
  refused, `*` and `?` within a name, `**` across directories, a pattern with a leading `/` from the source's root, none
  expanded) and the file is checked as a Mac's is, with the owner root or the running user, the rule of the
  configuration and the password file: a file that is another account's, a link, not regular, writable by group or
  others, over 64 KiB, not UTF-8, or with a line that is refused ends that pair `failed` with the cause
  `excludes-refused`, stores nothing and leaves the others to go on, and is never taken for an empty file. Why not any
  owner: what is protected is the completeness of the backup, and the account that owns a data directory (a service
  user) could otherwise leave out its own data in silence. **The restore test** of a dataset reads the file from the
  snapshot it compares (`<mountpoint>/.zfs/snapshot/<name>/.backup_excludes`, the file of that backup), never picks a
  file the patterns name and does not enter a directory they name; a picked file that is absent from the repository
  stays `failed` (the kit skipped there whenever the dataset had such a file), and a file that cannot be used makes the
  pair `failed` with `excludes-refused`. A tree's restore test picks from the snapshot and needs none. **Differs from the
  kit**: restic reads a pattern with a leading `/` as an absolute path of the file system and expands `$VAR`; preserve
  reads it from the source's root, expands nothing and refuses `!`. Only a host shows whether such a file exists and
  how it is written (no site repository renders one: searched in fundament, tum, dai and c-it-work).
- **The upload window** (P10, built): the keys `upload_limit_kib` (a whole number of KiB a second, at least 1) and
  `upload_limit_hours` (`"<start>-<end>"`, whole hours of the local day, `0 <= start < end <= 24`, fundament's form; `"0-24"`
  is every hour) of a `[[target]]`, both or neither, and only on a `[target.sftp]`: preserve limits in its own backend
  (`SftpBackend` writes in slices of 64 KiB, each waiting for its turn on one timeline of the connection, so that the
  bytes a second hold whatever number of threads write), and a key that is silently not obeyed is worse than a refusal.
  Refused at load: one key without the other, a limit of 0, hours that do not fit the form, and either key on a target
  with `repository`. The limit holds where `start <= local hour < end`, decided once per pair when its repository is opened
  for the store (as the kit decides once per source), so a store that runs past the window's edge keeps its decision;
  outside the hours a pair is not delayed, only unlimited. It limits what `run` uploads (trees, dumps and datasets, as
  the kit) and nothing else: not `prune`, `check`, `verify` or `reprovision`. Only a real provider's link shows that the
  pace holds there.
- **`writer`** (P10, built): `writer = false` on a `[[target]]` (true when left out) says that this machine is not the
  writer of that repository, as fundament's `backup_writer`: a rehearsal, or a second instance beside the live one,
  whose backup would become the newest snapshot of the live service's. `run` (the whole run, where any target of its
  pairs is one) and `prune <target>`, with `--dry-run` or not, are refused whole, before any lock, marker or ledger
  entry: outcome `not-run`, exit 3, stderr naming the target and saying that this instance is not its writer, in JSON
  the usual `error` record. A run with one such target among others is refused whole too: running the others would hide
  the mistake, and recording the refused pairs `not-run` would let them age into a critical alert on a host that
  declared it does not write them. The daemon's backup and prune jobs ask the same. `reprovision <target>` is not
  refused: a reader restores a fresh instance from the writer's latest snapshot and bootstraps one on a repository proven
  absent as a writer does; only the writes are the writer's. It never makes the repository (`repository` is `absent`,
  exit 0, stderr says it was not made because this instance is not its writer) and `seed` is always false. `check`,
  `verify`, `snapshots`, `ls`, `restore` and `health` are unaffected.
- **Not built.** Until P11 holds, no existing repository switches from the kit to preserve (the
  rule of one program that prunes, below).

## What the two predecessors require

Taken from the code of both; the library has to cover these before it can
replace either.

From fundament (`backup_engines/`):

- Verbs `run`, `prune`, `check`, `verify`, `snapshots`, `restore`, `mount`,
  `unmount`, `unlock`, `reprovision`; `run`, `prune` and `unlock` only on a
  machine declared the writer. p-reserve keeps `run`, `prune` (which forgets
  by the retention policy, then prunes; `forget` is not a verb), `check`,
  `verify`, `snapshots`, `restore`, `reprovision` (initialise only when the
  repository is proven absent), and adds `ls`, `health`, `status`, `serve`.
  `mount` and `unmount` are not in v1 (no FUSE). `unlock` is dropped while the
  engine is rustic, which takes no locks.
- Per-source tags (dataset name and `snap:<zfs snapshot>`), an exclude file
  in the source root, an upload limit that applies only inside a window of
  hours, a deadline per source and per operation.
- Its own locks (per repository, per dataset group, shared with `zfs_send`),
  exit code 75 when one is busy.
- The ledger written after every source; a run that ends early fails every
  source it did not reach.
- A check that reads a rotating subset of the data; a restore test that
  rotates through the datasets by quarter.
- `reprovision`: initialises a repository only when it is proven absent; for a
  service, restores the latest dump into a fresh instance, bootstraps it only
  on a repository proven absent or empty, and says `seed` where an initialised
  instance meets an empty repository.
- SFTP with a key file, a pinned `known_hosts` and strict host key checking;
  the password from a file.

From Atticus:

- A Secure Enclave SSH key served by an in-process agent, with a policy on
  what it signs; optionally a CA-signed certificate. **Not part of
  p-reserve**: this is p-ledge (`crates/p-ledge/SPEC.md`), and p-reserve is
  one of its clients.
- An APFS snapshot as the source, taken and mounted by a root daemon; Full
  Disk Access as a precondition that is checked and explained.
- A scheduler that prefers a quiet moment and forces a run past a maximum
  age; gates for network, power and an unreachable target.
- Automatic retention after a backup; a manual one from the UI.
- Setup from a profile file (`.attic`, TOML) with admin-locked keys.
- A snapshot browser with preview and restore of single items.

Where they disagree:

- **A run that began and never ended** is a `failed` ledger entry with the
  cause `interrupted`, found from the start marker at the next start; it keeps
  the last success, so the pair ages, and `health` reports it as a warning.
- **A snapshot with unreadable files.** Atticus counts it as a success
  ("complete with warnings"); fundament counts restic's exit 3 as a failure.
  Decided: it counts for freshness (a snapshot was made), is never shown as
  `ok`, is a warning in `health`, is recorded per source with the count of
  what could not be read, a run's outcome is the worst of its sources', and
  repeating it does not escalate it. One rule, not a setting per source.

## Platforms

The library and the command line are the same code on macOS and Linux. What
differs sits behind seams in the core, one implementation per platform:

| Seam | macOS | Linux |
|---|---|---|
| Source snapshot | APFS local snapshot, mounted read-only | ZFS snapshot; btrfs or LVM later; none (live tree) |
| The person's yes before contents are read | device owner authentication (`LAContext`), a part in Objective-C linked into `preserve` | none: a program of the person reads what preserve reads |
| SSH identity | an agent socket (p-ledge, which holds the Secure Enclave key) | key file; or any agent socket |
| Secrets (repository password) | file with mode 0600 in preserve's state directory | file with mode 0600; Secret Service on a desktop |
| Service manager | launchd (a daemon for snapshots, an agent for the user) | systemd (system unit; user unit on a desktop) |
| Idle, power, network state | IOKit, NWPathMonitor | logind, UPower, NetworkManager or netlink; absent on a server |
| Permissions preflight | Full Disk Access (TCC) | none |
| Tray | menu bar item | StatusNotifierItem (not on every desktop) |
| Updates | app updater | the distribution's packages |

A server has no idle or power state; the gates that read them are simply not
configured there. Of the idle, power and network seam the macOS side is written
(above, "The schedule"), by the system's commands rather than by calls of its
own, and the Linux side is not built.

p-reserve holds no SSH key and interprets nothing of the agent protocol. It
gives the `ssh` it starts an SSH agent socket or a key file, and that is all
it knows about keys. On macOS the key is p-ledge's, offered over pledge's XPC
service `de.c-it-work.procession.pledge.bound` to the signed p-reserve only,
judged by its code signing requirement on each message: p-reserve gives each
`ssh` it starts a socket of its own (a directory of mode 0700, only that
`ssh` as peer, frames of at most 256 KiB) and relays each frame to that
service; pledge's `agent.sock` offers that key to nobody (ADR
`preserves-bound-key-only-over-xpc` in `doc/adr/`).

Built (`p_reserve_core::relay`), tested on Linux against a model of libxpc
and, with a real `ssh`, `sshd` and `ssh-agent`, never on a Mac:

- The socket is `agent` in a new directory `p-reserve-ssh-<pid>-<n>` of the
  user's temporary directory as the system gives it. It is there as long as
  its `ssh` is.
- A connection is served only if its peer's process id (`LOCAL_PEERPID`) is
  that of the `ssh`, and only until preserve closes the socket, which it does
  before it reaps the `ssh`. Any other is dropped, with a line on stderr.
- Each of `ssh`'s connections has an XPC connection of its own, made at its
  first frame, with the requirement on pledge set before anything is sent:
  Developer ID of preserve's own team, the identifier
  `de.c-it-work.procession.pledge`. A frame is at most 256 KiB after its
  length and goes as it is, the length included; one message answers it,
  within 30 seconds.
- Without an answer the connection to `ssh` is closed, `ssh` is refused by
  the server, and the failure says what pledge's service did.
- A build from the checkout whose signature names no team has no requirement
  to set: its `ssh` is given pledge's `agent.sock`, and a line on stderr says
  so. A pledge
  that is not a release's offers the bound key there; a release's does not.
  A release's preserve never uses `agent.sock`, so against a pledge that is
  not a release's it has no way to the key.

pledge makes that key at its own setup and sends its public half to the site in the
enrolment request (ADR `a-macs-backup-key-travels-in-the-enrolment-request` in
`doc/adr/`). The desktop app makes no key and shows no key line: it finds the key with
`keys.list`, and where there is none says to set pledge up from a new invitation (the app
is not built).

The Keychain and TCC have no Rust-native access that matches Apple's own
APIs in every case. The macOS implementations of those seams may be a small
Swift or Objective-C part linked into the daemon, or a helper process. That
is decided when the seam is built, per seam.

### The desktop app

`p-reserve-gui` is the tray icon and one window. Because every view is data
from the daemon, the toolkit decides only how it is drawn. The candidates:

- **Web views served by the daemon, in a thin native window** (wry/tao, or
  Tauri around them). One set of views for macOS, Linux and a browser over
  `ssh -L` to a headless host, as p-layer does it. Costs: a web front end to
  build, and a look that is not native on either platform.
- **A Rust toolkit** (egui, iced, Slint). One code base, no web stack. Costs:
  not native either, weaker accessibility, and no view for a headless host.
- **Native per platform** (SwiftUI on macOS, GTK on Linux). The best fit on
  each. Costs: two apps to write and keep in step, which is the duplication
  this project exists to end. Tolerable only because the app holds no logic.

**Superseded for macOS.** The recommendation of the first candidate (web views) is
withdrawn there: preserve's Mac app is written new, in SwiftUI, in the code base it
shares with pledge's app, and is a client of the socket (ADR
`mac-apps-written-new-without-atticus`, whose ten requirements the protocol meets or
answers in `doc/socket-protocol.md`). `p-reserve-gui` gets no code. The Linux desktop
stays open, and the web-view candidate stays the one that also serves a headless host.

**The Mac app** (`mac/apps/`, product `preserve-app`; its `README.md` says what each
pane shows). Built: the menu bar item with the overall level and "Back up now"; the
panes Backup, Snapshots (browse, a text preview of the first 64 KiB, restore of one
entry to a new place), Jobs, Repository and Setup; the question as a notice that can
only be declined. It shows what the socket carries and nothing else, and declares
nothing: no request declares a source, a pair, a schedule or a retention. Where
several pairs are to be backed up it asks for one after the other, since a repository
takes one writing job. Its model is checked on Linux against a `preserve serve` of
the checkout. The Mac package has it as `/Applications/preserve.app`, signed under
`de.c-it-work.procession.preserve.app` with the hardened runtime and no entitlement
(`doc/mvp-install.md`, section 2): built against stand-ins. The views were never
compiled against SwiftUI, and nothing of it has run on a Mac; what a person's run is
to show of it is in `mac/hand-test/first-backup-run.sh` (`appsetup`, `app`,
`appaccess`).

## Repositories and restic

- The repository format is restic's. An existing Atticus or fundament
  repository is opened as it is; nothing is uploaded again. A test in the sweep, `continues_a_repository_restic_wrote`
  (restic 0.18.0 on the PATH, a local repository), shows it for the host's verbs: restic wrote the history, `preserve
  prune --dry-run` names the snapshots restic's `forget --dry-run` names for the same rules (counts, `unlimited` and
  durations over a month end and a 29 February), the first `preserve run` takes restic's newest snapshot of the tree as
  its parent, what it stored restores byte for byte by preserve and by restic, `preserve prune` with a host's rules
  (daily 7, weekly 4, monthly 12) removes what restic's forget would, and `restic check --read-data` finds the repository
  sound. Not shown by it: restic's versions before 0.18.0, a repository over SFTP, ZFS mounts and their device numbers,
  and `restic prune` while a preserve backup runs (unsafe, above).
- rustic does not take restic's locks. Per rustic's FAQ, both programs may
  use one repository, with one exception that matters: `restic prune` while
  rustic backs up is unsafe, because restic deletes at once and relies on a
  lock rustic never takes. `rustic prune` beside a restic backup is listed as
  safe, through rustic's delayed deletion.
- Rule for a migration: **a repository has one program that prunes.** While
  Atticus or fundament still writes to a repository, p-reserve reads it
  (browse, restore, verify) and does not prune. The switch of the writer is
  one step per repository, not a gradual one.
  On a Mac the switch is `preserve adopt site --retire` ("Reading a repository"): the key the old program opens with
  is deleted, so that it can neither write nor prune, and the rule holds by the repository and not by the old
  program's settings.
- `unlock` does not exist while the engine is rustic, which takes no restic
  locks; a lock left by a restic client stays that client's to clear. The
  hazard is the other direction: a restic client's `prune` beside p-reserve's
  backup is unsafe, because restic deletes at once and relies on the lock
  p-reserve never takes.
- p-reserve's own daemon, CLI and desktop app all go through one engine in one
  process where they can, so concurrent access from its own front ends is
  mostly not a question for the repository at all.

## Risks, and what is known

Checked against documentation in November 2026, and against the sources of
`rustic_backend`, OpenDAL and `openssh`; the SFTP row also against a run by
the owner on 2026-11-18 of `trial/run-trial.sh` (its results are the SFTP row).
The rest was not tried.

| Question | Known | Open |
|---|---|---|
| SFTP | `rustic_backend` reaches SFTP through OpenDAL, which drives the system `ssh` (the `openssh` crate). Unix only; no password login; host keys through a `known_hosts` strategy. | Run: a key file with strict checking works; an agent works with `key` naming the public half (`SSH_AUTH_SOCK` is inherited). Read: OpenDAL's sftp takes only `endpoint`, `root`, `user`, `key`, `known_hosts_strategy`. **A pinned `known_hosts` file cannot be passed**: strict checking fails unless the host key is in the real `~/.ssh/known_hosts` (run, A1/A2); no `-F`, no extra `-o`. Built: the backend of our own that spawns `ssh -s sftp` (below), so the pinned file is the only source of host keys. Open: open time and memory (the run did not finish). |
| Maturity | `rustic_core` 0.13.0 and `rustic_backend` 0.7.0 (August 2026). rustic's own comparison page lists few tests against restic's coverage. | Its current stability statement; an older README advised against production use. |
| Toolchain | `rustic_core` and `rustic_backend` state a minimum rustc of 1.91. | Decided: the workspace has one `rust-version` for all crates, raised to what its dependencies need (1.91). The dependency closure of `rustic_core` 0.14.0 and `rustic_backend` 0.8.0 (default features, OpenDAL included) builds offline from the unpacked registry; adding it took 4 min 17 s of a debug build on a loaded machine (about 700 crates in all), and a test build of the three p-reserve crates with optimised dependencies about 30 min on the same machine. Debug-build dependencies make the key derivation and the index load about 30 times slower (140 s against 4 s): the workspace wants `[profile.dev.package."*"] opt-level = 2` (requested from the orchestrator). |
| Fresh snapshot mounts | restic needs `device-id-for-hardlinks`, or every run from a freshly mounted ZFS snapshot rewrites every tree. | Read from the source, not run: rustic's `set_devid` defaults to `hardlink` (the device id only for hardlinks), and its parent match compares size, mtime, ctime and inode, not the device. Run against a real fresh mount. P9 builds the mount and the read from it, shown in the guest with a model of ZFS and with restic writing the first snapshot at a stand-in path (the next backup has it as its parent); the device id and a real mount are not shown here: a run on a host with ZFS (the trial machine of fundament has one) is the check. |
| macOS metadata | - | Extended attributes, ACLs, flags, resource forks, firmlinks, compared with restic. |
| Index held open | Measured once, release build, a tiny local repository, on a machine with a load average of about 145: init and one snapshot 6.3 s, open and load the index 4.3 s (a debug build: 140 s, nearly all in dependencies, see the Toolchain row). Memory not measured. Observed with a repository written by restic 0.19.0 (local, temporary): the engine lists, reads and restores it with matching SHA-256; opening takes no lock and changes nothing; while a `restic backup` holds its lock the repository opens and reads normally (rustic neither waits nor refuses); a snapshot written after the open is listed at once (the list is read from the repository each time) but its data is not in the loaded index, so reading it fails with `failed` ("Tree ID ... not found in index") until the repository is opened again: the daemon must reopen when that happens, or when it learns of a new snapshot. Measured through the daemon on 2026-12-07 (release build, Linux, a local repository made by preserve, one data blob per file, load average about 20): at 100 000, 500 000 and 1 000 000 blobs (index files 3.9, 19 and 39 MiB) opening and the first `ls` took 0.4, 0.4 and 0.4 to 0.5 s, a later `ls` of 500 entries 4 to 6 ms; resident memory with the repository open was about 30, 70 and 105 to 145 MiB (11 MiB before), the peak while opening 140, 140 and 180 to 210 MiB, and after closing 30, 50 and 60 to 100 MiB stayed with the process. The daemon learns of another writer when a read fails (the reopen rule). | A repository on a server, where the index files and every tree not yet cached cross the network; memory on a Mac; a repository written by restic over years (the Atticus test repository: about 1.4 million files, 233 index files). |

OpenDAL's SFTP cannot be given a pinned `known_hosts`, so the first fallback
is what preserve uses: `p_reserve_core::sftp::SftpBackend`, a backend of our own
on `rustic_core`'s backend trait that spawns `ssh -s sftp` and speaks the
protocol with `openssh-sftp-client` over its pipes (both already in the
lockfile through OpenDAL). Its command line is `sftp::ssh_arguments`: no
`ssh_config` (`-F /dev/null`), the pinned file as the only host keys
(`UserKnownHostsFile`, `GlobalKnownHostsFile=/dev/null`), `StrictHostKeyChecking=yes`
and `UpdateHostKeys=no` so that an unknown or changed key ends the connection and
ssh never writes to the pinned file, `BatchMode`, nothing forwarded, and one
named identity with `IdentitiesOnly`: a key file, or the public half of a key
held by the agent on `agent_socket` (no agent given is no agent, never
`SSH_AUTH_SOCK`). The site's target of a Mac names no identity file
(`IdentityFile=none`, `IdentitiesOnly=no`) and logs in with what the agent on
`agent_socket` offers; with a `relay` that socket is one of the connection's own
("Platforms"). The layout is restic's; a file is written under a temporary
name and renamed, with mode 0600, directories 0700 (best effort where a server
refuses the mode). There is no reconnect: an operation on an ended connection
fails and the repository is opened again. `RusticEngine::open_sftp` opens a
repository through it, and a `[target.sftp]` of the configuration names it with
a key file. On a Mac the host key is the one of pledge's answer ("Reading a
repository"). Tested against a local `sshd` only
(`crates/p-reserve-core/tests/sftp.rs`, and as processes with a relative `path`
`crates/p-reserve/tests/sftp.rs`); not run against a provider. The other fallback
remains: the restic command line behind the same `Engine` trait, which keeps the
single core and loses the open index.

## Order of work

1. **SFTP trial on Linux.** The `rustic` binary, then ten lines on
   `rustic_core`, against a copy of a fundament repository: open, list
   snapshots, list a directory, restore a file. With a key file and a pinned
   `known_hosts`.
2. **SFTP trial on macOS** against an Atticus repository through the Atticus
   agent socket.
3. **Read-only engine**: `snapshots`, `list`, `dump`, `restore` behind
   `Engine`; `preserve snapshots`, `ls`, `restore`. Verified with fundament's
   restore test (SHA-256 against the source snapshot) run through p-reserve.
   (Built and tested against local repositories in a temporary directory, one
   written by rustic and one by restic 0.19.0, with the SHA-256 restore test
   against a source tree. The SFTP backend is tested separately, against a local
   `sshd` on a port of its own: `PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve-core --features testing --offline --test sftp`,
   and the verbs on a `[target.sftp]` with `PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve --features engine-tests --offline --test sftp`.
   Not run on a Mac, and not against an Atticus repository or a real site.) The engine tests are not in the
   default run: `cargo test -p p-reserve-core --features testing --offline --test engine`
   and `cargo test -p p-reserve --features engine-tests --offline`.)
4. **The daemon and the socket**; `ls` answered from an open repository.
   Measure open time and memory. (The daemon, its socket, state and jobs are built and tested as
   processes against a real repository in a temporary directory, not on a Mac: `hello`, `status`, `health`,
   the listings, `subscribe`, `jobs`, `attach`, `cancel`, `backup` and `reprovision`. Browsing from an open
   repository was built after them: `snapshots`, `ls`, `read`, the reopen rule, and open time and memory measured
   on Linux ("Risks", index held open). The question of the person's yes on a Mac, for these and for `preserve ls`,
   `restore`, `check` and `verify`, is built, tested on Linux with the person faked, and not compiled or run on a Mac. The job `restore`
   was built after it, tested on Linux against a real repository.)
5. **Ledger persistence and `preserve health`**; fundament's metrics from
   p-reserve's ledger. (Done, in `p-reserve-core` and `preserve health`.)
6. **Backup of a tree**, then of a snapshot source on each platform; forget
   and prune; check. From here a repository can switch its writer. (Backup of a tree,
   `preserve run`, `reprovision`, `prune`, `check` and `verify` are built, tested against local repositories and, for the library,
   against a local `sshd`; not run on a Mac.)
7. **Schedule and gates.** (Built in the daemon, tested on Linux with the seams faked and, for the target
   gate, as a process against a real repository; the macOS seams are not run.)
8. **The desktop app**, read-only views first.
9. Platform seams for secrets as each front end needs them; the bound key
   from p-ledge once p-ledge serves one.

Steps 1 and 2 are days, not weeks, and either can end the plan as written.

## Open decisions

- The desktop app's toolkit (above). On macOS a SwiftUI app written new
  (ADR `mac-apps-written-new-without-atticus`); no Rust toolkit is chosen;
  the Linux desktop is decided later; `p-reserve-gui` has no code.
- Decided: a host runs one-shot verbs from systemd timers; the daemon is for
  where something stays open. The CLI works fully without a daemon.
- Decided on 2026-12-07: privilege on macOS. A root helper reached over XPC
  by the signed preserve only takes, mounts and removes APFS snapshots;
  preserve runs as the user with Full Disk Access
  ([the ADR](adr/mac-snapshots-through-a-root-helper.md)). What widens on
  preserve's socket on a Mac and its checks:
  [the ADR](../../doc/adr/what-widens-on-preserves-socket.md).
- Decided on 2026-12-07: on a Linux host preserve's one-shot verbs replace
  restic and fundament's kit for restic targets; fundament keeps the schedule,
  the units, sanoid, `zfs_send`, the quota probe and the collectors; one
  binary with the same verbs; the register line written by preserve
  ([the ADR](../../doc/adr/preserve-is-the-hosts-backup-command-line-on-linux.md)).
- Decided on 2026-11-18: two Mac apps, one for pledge and one for p-reserve,
  from one Swift code base; on 2026-12-08 that they are written new
  ([the ADR](../../doc/adr/mac-apps-written-new-without-atticus.md)).
- The profile format: `.attic` as it is, or a new one that reads `.attic`.
  For a site's Mac it is answered: the target comes from the site bundle
  through pledge ([the ADR](../../doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md)).
- The name of the product a user sees. `preserve` is the binary; an app may
  carry another.
- Whether p-reserve is published on crates.io like its siblings. The crates
  are `publish = false` until that is decided.
