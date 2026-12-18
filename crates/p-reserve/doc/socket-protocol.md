# The daemon's socket protocol

*Explanation.*

How a front end (the command line, `preserve-gui`, a later web view) talks to
`preserve serve`: the transport, the messages, state and events, jobs, and
whose paths are named. The decisions are
`preserve-jobs-outlive-their-connection`,
`preserve-serves-only-its-own-uid` and, since 2026-12-07,
[`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md).

## Transport

- **Socket**: `p-reserve.sock`, mode 0600, in a directory made 0700 and owned
  by the daemon's user. Per-user daemon (workstation):
  `$XDG_RUNTIME_DIR/p-reserve/` on Linux,
  `~/Library/Application Support/p-reserve/` on macOS. Host daemon:
  `/run/p-reserve/`.
- **Peer**: read at accept with `p_ermit::peer::admit` and `Policy::OwnUser`
  (also reachable as `p_act::peer`); no copy of the lookup. A peer whose
  credentials cannot be read is dropped, told nothing, and the throttled log
  line is the lookup's.
- **What widens** (since 2026-12-07,
  [`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md)):
  on macOS, preserve carries Full Disk Access and reaches its repository with
  a key no other program of the person gets, so the peer rule alone is not
  enough there. `ls`, `stat`, `find`, `read` and `restore` wait for the
  person's yes (below, "Questions"); no request carries a target's values,
  and the one request about a target is `target.from-site`, which takes the
  site's target from pledge. Nothing on this socket rests on a peer's code
  signature. On Linux nothing is asked.
- **Framing**: one JSON object per line, UTF-8, ended by `\n`, read with
  `p_act::exchange::LineBuffer::with_limit`: a request at most 64 KiB, an
  answer or an event at most 1 MiB. A longer line ends the connection
  (`ExchangeError::LineTooLong`). Lists are paged, so no answer needs more.
- Every message has `schema_version` (an integer, 1) and `type`.

## Messages

The client sends `hello`, then requests:
`{"schema_version":1,"type":"<op>","id":"<the client's string, at most 64 bytes>", ...}`.
The daemon sends:

- `answer`: `{"type":"answer","id":..., "result":{...}}`, exactly one per
  request; for a job the result says `accepted` and carries the job.
- `error`: `{"type":"error","id":..., "code":"<code>", ...}` in place of the
  answer. The codes are a closed list: the outcomes by name (`no-repository`,
  `locked`, `wrong-password`, `timed-out`, `failed`), and `bad-request`,
  `unsupported`, `not-found`, `busy` (with the job that holds it),
  `too-large`, `refused` (a rule said no, or the person did not say yes),
  `no-backup` (pledge keeps no target from the site), `shutting-down`.
- `event`: `{"type":"event","subscription":"<id>","seq":n,"topic":"...", ...}`.

**No engine text on the wire.** There is no `detail`: the engine's own words
(rustic quotes paths and repository data) go to the daemon's log only,
escaped and cut (`p_ermit::text::escape_clipped`, 512 characters). A name or
a path in an answer is the escaped form of its bytes
(`p_ermit::text::escape_bytes`), and a record that holds one says
`"escaped": true`.

**Codes per meaning, no nouns of one platform** (requirement 4 of
[`mac-apps-written-new-without-atticus`](../../../doc/adr/mac-apps-written-new-without-atticus.md)).
Every member name and every code on this socket, and every value that reaches
it from elsewhere (a ledger cause, a health reason, an outcome), says what is
the case for the backup in words that would be right on any platform where
the same thing happened. None names a product, service, file system, tool or
settings place of one platform: not Full Disk Access, TCC, Keychain, APFS,
`tmutil`, launchd or XPC. The names of procession's own parts (helper,
snapshot, source, target, key) are not such nouns. The front end words a code
for its platform and says there how to fix it; those words never travel on the
socket. So preserve's grant to read what the platform withholds from a program
is `file_access` (below, `status`), a backup that does not start for want of it
has the cause `no-file-access`, and a helper that wants the same grant gives
the cause `helper-needs-file-access`. The helper's own protocol
(`doc/helper-protocol.md`), which only Mac programs speak, is outside the rule;
preserve maps its codes to causes.

**Strictness.** The daemon refuses with `bad-request` a request with an
unknown member, an unknown type, a wrong version, or a second object on a
line; the connection stays unless the line was too long. A client ignores
unknown members of answers and events. A change that adds a member or a value
keeps `schema_version`; one that removes or reinterprets a member bumps it.

**`hello`** is the first message from each side. The client gives its name and
`schema_version`; the daemon answers with its `schema_version`, its version
and `can`, the list of what this daemon does (`browse`, `restore`, `backup`,
`prune`, `check`, `verify`, `excludes`, `schedule`, `jobs`, `target-from-site`,
...). A front end hides what is not listed. A version the daemon does not speak gets
`error unsupported`, then the close.

**Questions** (since 2026-12-07; point 3 of the record). The repository
password comes from a file or the platform's secret store, and an SSH key's
approval is p-ledge's. The one question is on macOS: the first `ls`, `stat`,
`find`, `read` or `restore` on a connection waits while the daemon asks macOS
for the device owner's authentication (Touch ID or the login password), with
a fixed reason that names what is asked and the targets; macOS draws it, no
front end does. The yes holds for that connection until it closes, and at
most 30 minutes. Every front end sees the question as an event: an
identifier, labelled fields (`asks`: `browse`; `targets`), a deadline of 60
seconds, closed with a reason (`approved`, `declined`, `timed-out`,
`connection-closed`). A front end may send `decline {question}`; no request
approves. A declined or timed-out question ends the waiting request with
`refused`.

## Reading: state first, then events

- `status`: the whole present state in one answer: the daemon, `can`, the
  targets (name, reachable, open or not), the declared pairs with their
  health (`p_reserve_core::health`: level, freshness per pair, last outcome,
  unreadable count, `last_snapshot`, reasons as codes), running and recent jobs, the schedule,
  and `seq`, the number of the last event reflected in it. On a Mac also
  `file_access`: whether the daemon's process may read the files the platform
  withholds from a program the person has not granted it, `granted`, `missing`
  or `unknown`, checked anew for each `status` by the same check that runs
  before a backup (record
  [`mac-snapshots-through-a-root-helper`](../adr/mac-snapshots-through-a-root-helper.md),
  point 11 and its correction). Where the platform has no such grant (Linux)
  the member is absent and a front end shows nothing for it. No event carries
  it: the daemon does not watch the grant, so a front end asks `status` again
  when it wants the answer current (the app after the person opened the
  settings pane, or when it comes to the front). A backup the check stops is
  the pair's ledger entry `failed` with the cause `no-file-access`; that shows
  in the pair's health, and so through the `health` topic.
- `health`: the same health as `preserve health`, its exit code included. It
  carries no `file_access`: health judges the ledger, and the exit code stays
  what it is.
- `targets`, `sources`, `jobs`, `job {job}`: one list per noun. `targets`
  only lists; no request adds a target or changes a target's values. On
  macOS (since 2026-12-07,
  [`on-a-mac-preserve-backs-up-only-to-the-sites-target`](../adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md))
  `targets` holds one target, `site`, whose values preserve takes from
  pledge before each verb that opens a repository; a `[[target]]` in the
  configuration is refused there at load.
- `target.from-site`, no arguments: the daemon asks pledge `backup.target`
  over pledge's XPC service (ADR
  [`preserve-asks-pledge-for-its-target-over-xpc`](../../../doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md))
  and takes the site's target; it keeps no copy
  of the values and asks pledge again before each run. It answers
  `no-backup` where pledge keeps none, and `unsupported` until pledge admits
  the daemon.
- `subscribe {topics:[...]}`, topics `jobs`, `health`, `targets`, `schedule`.
  The answer carries the current `seq`; each later event carries `seq` one
  higher, so a client that asked for `status` ignores older events and sees a
  gap. **An event carries the whole changed object** (a job, a pair's health),
  never a delta: no event is the only carrier of a fact, and a client that
  missed one is right again after the next `status` or the next event about
  the same object.
- Browsing, bound to the connection:
  - `snapshots {target}`: id, time, host, paths, tags, and what is known of
    each snapshot's unreadable count and, where it has a summary, its `files` and `bytes`.
  - `ls {target, snapshot, path, cursor?, limit?}`: `limit` at most 500; the
    answer has `entries` (name, kind, size, mtime) and `next` (a cursor or
    null), answered from the open repository.
  - `read {target, snapshot, path, offset, length}`: at most 64 KiB, base64,
    for a preview. A preview is a sequence of requests: nothing streams, and
    abandoning it needs no cancel.
  - `stat`, later `find`.

## Jobs, and what closing a connection does

A job is `backup`, `prune`, `check`, `verify`, `reprovision` or `restore`;
editing the excludes or the schedule are short requests, not jobs. A request
for a job is answered at once:

```json
{"type":"restore","id":"1","target":"offsite","snapshot":"dbc721c9","paths":["/home/a"],"destination":"/tmp/out"}
{"type":"answer","id":"1","result":{"accepted":true,"job":"j-5f3a-17"}}
```

A job has an identifier (issued by the daemon, unique across restarts through
a boot component), a `kind`, its `target` or `source`, a `state` (`queued`,
`running`, `cancelling`, `finished`), when finished an `outcome` (an
`Outcome` name, or `cancelled`, a job result and not a ledger outcome), and
counts (bytes, files, unreadable). Progress is an event with topic `job` and
the whole job, at most 4 per second per job.

| Operation | When its connection closes | What ends it |
|---|---|---|
| `status`, `health`, listings, `snapshots`, `ls`, `read`, `stat` | the request is dropped | finishing, or closing |
| `subscribe`, `attach` | the subscription ends | `unsubscribe`, or closing |
| `backup` (scheduled or asked), `prune`, `check`, `verify`, `reprovision` | nothing: the job goes on | finishing, or `cancel {job}` |
| `restore` | nothing: the job goes on | finishing, or `cancel {job}` |

- `jobs` lists running and recent jobs, the last 100, from memory. Before a
  writing job (`backup`, `prune`, `check`, `reprovision`) starts, the daemon
  and the one-shot command line alike write a start marker
  (`p_reserve_core::marker`: a 0600 file in a 0700 directory, locked for the
  life of the job). When the job ends the ledger is saved and the marker
  removed. At the next start a marker nobody holds becomes, for each of its
  pairs, a ledger entry `failed` with the cause `interrupted`, unless the
  ledger already records a run of that pair at or after the marker's start; a
  marker whose lock is held belongs to a running job and is left alone.
- `attach {job}` subscribes to one job and answers with its present state
  first, then events.
- `cancel {job}` answers at once; the job goes `cancelling`, then `finished`
  with `cancelled`. A cancel is honoured up to the point where the engine
  saves the snapshot; after that the job ends with its real outcome (`ok` or
  `incomplete`), the ledger is updated, and the job says `cancel_late: true`.
  A cancel for a finished job answers with the finished state; an unknown job
  is `not-found`.
- Per repository one writing job at a time; a second is `busy` and names the
  job that holds it. Restores and reads share. When the schedule comes due for
  a pair while a job for that pair runs, whoever started it, the running job
  counts as that run. Only when no job for the pair runs and another writing
  job holds the repository is the scheduled run `deferred`, and tried again at
  the next tick. The daemon enforces a repository's one pruning program
  (`SPEC.md`, "Repositories and restic") for its own jobs only.

## Paths and stores belong to the daemon

A restore `destination`, an exclude rule and a source are paths on the
daemon's machine. A front end names them; it does not read or write them. A
`restore` destination must be absolute and must not exist (a file) or must
not exist or be empty (a directory); there is no `overwrite`. The daemon
applies the same checks as the command line (`SPEC.md`: a restore never
overwrites or deletes). The
exclude rules of a source, the prune marker and the schedule are nouns the
daemon owns; their names are set when their unit is built. Until then the
daemon does not list them in `can`, and no front end reads a file instead.

## Corrections

- 2026-12-07: what `preserve serve` fixes where the page left it open, and where its engine is narrower than the
  page. Nothing of a decision of the two records changes.
  - **Who may do what.** Nothing rests on the peer's code signature; the peer is the daemon's own uid and no other.
    The requests that read a repository's contents (`ls`, `stat`, `find`, `read`, `restore`) and the one that sets
    a target (`target.from-site`) widen what a peer can do on a Mac; their check is the draft record
    `what-widens-on-preserves-socket` in `doc/adr/`, and this daemon does not serve them: they answer
    `unsupported` and are not in `can`. `snapshots`, `prune`, `check` and `verify` are not served either, as
    nothing opens a repository for a reader yet.
  - **`hello`.** The client's `hello` carries `client` (at most 64 bytes) and may carry an `id`; the daemon's
    answer has `type` `hello`, `version`, `can` and that `id`. Any other request before it is `bad-request`; so is
    a second `hello`. `can` of this build: `jobs`, and `backup` and `reprovision` where the build has the engine.
  - **`reason`.** A `bad-request`, `unsupported` or `refused` carries `reason`, a fixed word and never text of the
    peer or of the engine: `not-json` (also a second object on a line and a key given twice), `not-an-object`,
    `bad-id`, `no-id`, `no-type`, `wrong-version`, `unknown-type`, `bad-member` (an unknown member, a member
    missing or of the wrong kind), `hello-first`, `hello-again`, `topic`, `too-many-subscriptions`,
    `too-many-connections`.
  - **Requests.** `backup {source, target}` is one job for a declared pair; `reprovision {target}` is one job for a
    declared target; a name that is not declared is `not-found`. A reprovision job makes the repository only: it
    restores no dump source and makes no guard. `cancel {job}`, `job {job}` and `attach {job}`
    name a job; `subscribe {topics}` takes one to four of `jobs` and `health` (`targets` and `schedule` are
    `unsupported` until something reports them) and answers `{subscription, seq}`; `unsubscribe
    {subscription}`. `status` is `{daemon, can, targets, sources, health, jobs, seq}`, `health` the same `health`
    as `preserve health --format json` with its `exit_code`. A target is `{name, open}` and carries no
    `repository`, which may hold a user name or a path; `reachable` is added when a repository is held open.
  - **Events.** `seq` is one counter of the whole daemon: a subscriber of fewer topics than it has sees numbers
    that are not losses. A job event carries `job`, a health event `pair`, each whole. The answer to a job request
    comes before the first event about that job.
  - **A job** has `job`, `kind`, `target`, `source` (a backup), `state`, `started`, `finished`, `outcome`,
    `bytes`, `files`, `unreadable` and, where they apply, `snapshot` (a backup), `repository` (`initialised` or
    `exists`, a reprovision) and `cancel_late`. One job is one pair, so a `backup` of several pairs is several
    requests.
  - **Cancel.** The page says a cancel is honoured up to the point where the engine saves the snapshot. The engine
    has no point to stop at once it has started a backup, so this daemon honours a cancel until it starts the
    engine; a cancel after that is `cancel_late` and the job ends with its real outcome. `cancelled` still means
    that nothing was stored and the ledger was not touched.
  - **Limits.** See `SPEC.md`, "The daemon".
- 2026-12-07: the schedule, which the page names and leaves to its unit (`SPEC.md`, "The schedule").
  - A daemon that keeps one lists `schedule` in `can`, gives `status` the member `schedule` (`every`, `max_age` in
    seconds, `pairs`: `source`, `target`, `state`, and `next` for `later` or `holds` for `deferred`) and serves
    the topic `schedule`, whose event carries that whole object as `schedule`. Without one the member is absent and
    the topic is `unsupported`.
  - A scheduled backup is a job like any other; nothing in the job says who asked for it.
  - No request changes the schedule yet: it is the configuration's, read once at start. (A Mac's person changes it
    since 2026-12-18, below.)
- 2026-12-07: browsing. `snapshots`, `ls` and `read` are served, from a repository held open while a connection
  that has read it is there. What the page left open, and nothing of a decision of the records changes.
  - **Who may read.** The record `what-widens-on-preserves-socket` is accepted (the entry above calls it a draft).
    The question it asks on a Mac is not built, so a build for anything but Linux answers `ls` and `read`
    `unsupported` and has no `browse` in `can`; `snapshots` is served. `stat`, `find` and `restore` are not built.
  - **Paths of a request** are written as the names of an answer are (a backslash doubled, `\u{...}`, `\x{..}`), so
    that a name is handed back as it was given. A path that is not in that form, or has `..`, is `bad-request`.
  - **Pages.** `snapshots` takes `cursor` and `limit` as `ls` does. A page has at most 500 records and fewer where
    they would not fit a message; `next` is null at the end. A cursor is the daemon's own word, for the same
    request; one that does not go with it is `bad-request` with the reason `cursor`.
  - **Answers.** `snapshots`: `{target, snapshots, next}`, each record as `preserve snapshots --format json` writes
    it, with `unreadable` only where the snapshot says a count above zero. `ls`: `{target, snapshot, entries, next}`
    and `read`: `{target, snapshot, offset, size, data}`, where `snapshot` is the full id that was read. `length`
    is 1 to 65536; an offset at or past the end gives empty `data`.
  - **Errors** of a read: `not-found` (no such target, snapshot, or nothing of the asked kind at the path),
    `no-repository`, `wrong-password`, `failed`; `refused` with the reason `too-many-requests`.
  - **Targets.** A target is `{name, open}` and, after the first try to open it, `reachable`. The topic `targets`
    is served; its event carries `target`, whole.
- 2026-12-07: the question ("Questions"), which this daemon now asks on a Mac, so that the requests of the first
  correction that read contents are no longer `unsupported` there: `ls` and `read` are served behind it; `stat`,
  `find` and `restore` are still not built and `target.from-site` is not. What the page left open, and where it says
  less than the daemon does. Nothing of a decision changes.
  - A daemon that asks lists `questions` in `can`, gives `status` the member `questions` (the open ones: none or
    one) and serves the topic `questions`, whose event carries the whole question as `question`. A front end that
    does not subscribe is not told. Elsewhere the member is absent, and the topic and `decline` are `unsupported`.
  - A question is `{question, asks: "browse", targets, deadline}` and, once closed, `closed` with the reason.
    `deadline` is in seconds of the Unix epoch. `targets` are every declared target: the yes is the connection's.
  - One question is open at a time. A request of another connection that needs a yes waits its turn, and its 60
    seconds start when its question is asked.
  - `decline {question}` answers with the closed question; one that is not open is `not-found`. Any greeted client
    may send it, whoever asked.
  - A request that ends without a yes is `refused` with `reason` `declined` or `timed-out`. That ends every request
    of the connection that was waiting by then; one sent afterwards asks again. `declined` is also what a prompt
    macOS could not show ends with.
  - `subscribe` takes one to five topics (six since 2026-12-18, with `settings`).
- 2026-12-07: `target.from-site`, which this daemon now serves on a Mac (the two records on a Mac's target), so that
  the correction of the same day that calls it not built no longer holds. What the page left open, and where it says
  less than the daemon does. Nothing of a decision changes.
  - A daemon on a Mac with the engine lists `target-from-site` in `can`. Elsewhere the request is `unsupported`.
  - The answer is `{target: "site"}`, and has `password` where this request made the repository password: that one
    answer holds it, and no event, job or log does. A front end shows it to the person and keeps no copy.
  - Errors: `no-backup`; `unsupported` where pledge does not admit the daemon or says no; `failed` where pledge does
    not answer or cannot give the target, or the password cannot be kept. A read of the site's repository ends with
    the same codes where pledge gives no answer, and says nothing about `reachable` then.
  - A finished job may carry `cause`, a ledger cause: for a Mac's target `no-backup`, `unavailable`, `refused` or
    `pledge-unreachable`.
- 2026-12-18: the count and size of the last snapshot (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`,
  point 3). Nothing of a decision changes.
  - **Health.** Each pair of `health`, and so of `status` and of the event of the topic `health`, may carry
    `last_snapshot`: `{files, bytes, previous_files?}`, the files and bytes of the snapshot of the last success, from the
    engine's summary, and the files of the success before. It is absent where the ledger has no count. The counts are
    numbers; no path or name comes with them.
  - **Two reasons**, on a Mac only: `empty-snapshot` (`files` is 0) and `snapshot-shrank` (`files` is below half of
    `previous_files`, which is at least 100), each a warning. On a host the counts are carried and judge nothing.
  - **`snapshots`.** A record has `files` and `bytes` where the snapshot has a summary, and none where it has not.
- 2026-12-07: the health of a Mac's pairs is judged by the site's two limits (`SPEC.md`, "Health"). Where pledge gives
  none, every pair carries the reason `limits-unknown` and is at least a warning. `status` and `health` ask pledge each
  time.
- 2026-12-07: `restore`, which this daemon now serves where it serves `ls` and `read` (behind the question on a Mac),
  so that the corrections above that call it not built no longer hold; `can` lists `restore` there. What the page
  left open, and where it says less than the daemon does. Nothing of a decision changes.
  - **One path.** `paths` holds exactly one path, restored as `preserve restore` does it. How several would lie under
    one destination is not set: more than one is `unsupported` with the reason `one-path`.
  - **Writing of paths.** `destination` is written as every path of a request is, and is absolute, without `..` and
    UTF-8; otherwise `bad-request`.
  - **The destination** is looked at after the yes, never before. One that is a file, a link or a directory that is
    not empty is `refused` with the reason `destination-exists`; one that cannot be looked at is `failed`.
  - **Turns.** One restore writes at a time; the others are `queued`. With 8 unfinished, another is `busy` and names
    the oldest.
  - **The job** has no `source` and no `snapshot`, and names no path: every client sees the jobs. `bytes` and `files`
    are set when it ends; progress events are its changes of state.
  - **Cancel.** Honoured while the job waits and while the engine works out what to write: `cancelled`, no file
    written, directories already made stay. After that the engine has no point to stop at, and the job ends with its
    real outcome and `cancel_late: true`.
- 2026-12-07: `prune`, `check` and `verify`, which this daemon now serves (`SPEC.md`, "Keeping a repository in
  order"), so that the corrections above that call them not served no longer hold. `can` lists `prune` where the build
  has the engine, `check` and `verify` also only where there is a way to ask or nothing to ask. What the page left
  open, and where the daemon differs from it. Nothing of a decision changes.
  - **Requests.** Each is `{target}`. One `verify` job tests every declared pair of the target: unlike `backup`, whose
    job is one pair. All three hold the repository, so a second writing job is `busy`. `refused` with `reason`
    `no-retention` or `no-pair` where there is nothing to do; an unknown target is `not-found`.
  - **The question.** `check` and `verify` wait behind it as `ls` does, and are not accepted for a connection that is
    gone. `prune` asks nothing, and neither do the jobs the daemon starts itself.
  - **The job** has no `source` and no `snapshot`. Finished, it has `outcome` (`ok`, `failed`, an outcome name or
    `cancelled`; `not-run` where it was skipped), `cause` where it is not `ok`, and `forgotten` and `kept` (a prune
    that ran), `errors` and `warnings` (a check that ran) or `result` (`verified`, `skipped`, `failed`). No path and
    no word of the engine is in it.
  - **Health.** `health`, and so `status`, has `targets`: `{target, level, reasons, prune?, check?, verify?}`, a job
    `{at, result, last_success?, cause?}`, `reasons` of `prune-failed`, `check-failed`, `verify-failed`. The `health`
    topic's event for one carries `target`, whole.
- 2026-12-07: a finished job's `cause` may also be `own-signature`, for a Mac's target: the daemon's own code signature
  does not read as a release's or could not be read, so pledge was not asked (ADR
  `a-release-build-never-takes-the-development-form`). `target.from-site` and the reads of the site's repository end
  `failed` then. Nothing of a decision changes.
- 2026-12-17: a finished backup job's `cause` may also be `excludes-refused`, for a Mac: the person's `~/.backup_excludes`
  cannot be used (another owner, a write bit, a link, too large, a refused line) and the backup stored nothing; the
  default list is not taken in its place. A Mac that has no `[[source]]` in its file now declares the source `home`
  (`sources`), keeps a schedule of its own (`status.schedule`) and prunes at most every 24 hours after a scheduled backup.
  No command, member or hold word is new.
- 2026-12-18: what a Mac's person changes of what is backed up, the sources and the excludes (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`,
  point 2; `crates/p-reserve/SPEC.md`, "What a person changes of what is backed up"). A Mac's requests: elsewhere they are
  `unsupported`. The schedule and the retention are in the entry after this one. Nothing of a decision changes.
  - **`can`** says `settings`. `subscribe` takes one to six topics: the topic `settings` is refused (`unsupported`, reason
    `topic`) where `can` has no `settings`. Its event carries the whole `settings` as `settings`, at every change,
    whoever made it, a hand edit of `~/.backup_excludes` included; a hand edit is told at the next `status`, the next backup
    and the next look of the schedule.
  - **`status.settings`** is `{sources, excludes, bounds}`. `sources`: `{from, revision, list}`, `from` `default`, `file`
    or `person`, `list` of `{name, path, escaped}` as `sources` gives them. `excludes`: `{from, revision, lines, refused?}`,
    `from` `default` (the built-in list, which `lines` then is) or `person` (the file), `lines` as the file holds them
    (comments and empty lines included, each a string, the person's own text and not escaped), `refused` `{reason, line?}`
    where the file cannot be used: `reason` one of `link`, `unreadable`, `not-a-file`, `other-owner`, `writable`,
    `too-large`, `not-utf8` (the file), `takes-back`, `control-character`, `trailing-backslash`, `open-class`, `open-group`,
    `double-star` (a line, with its number `line`). `bounds`: `{sources_max}`. `revision` is the daemon's word for the state
    of that part; the excludes' is of the file's bytes.
  - **Requests**, each with `base`, the `revision` of the part the front end saw: `sources.add {name, path}`, `sources.remove
    {name}`, `sources.reset` (back to the default `home`), `excludes.set {lines}` (the whole file, one line each, at most
    64 KiB) and `excludes.reset` (removes the file). They answer `{sources: ...}` (the new part) or `{excludes: ...}`.
    `name` is a name as everywhere (`[a-z0-9][a-z0-9._-]{0,63}`), `path` an absolute path in the written form of a request's
    paths and UTF-8; the daemon keeps the real path (links resolved). A source is added to the list the person has; while
    the list is the default, the home does not count as one that the new source overlaps.
  - **Refusals.** `bad-request` with the reasons `name` and `path`, or `bad-member`. `refused` with the reason
    `set-in-file` (`p-reserve.toml` declares the sources), `changed` (`base` is not the present `revision`: the answer carries
    the present `settings`), `exists`, `too-many`, `not-a-directory` (not one the account can enter, or not there),
    `out-of-bounds` with `member` `path` (outside the person's home) or `lines` (over 64 KiB), `always-left-out` (inside
    preserve's or pledge's state directory), `overlaps`, `last-source` and `excludes-line` with `line`, the number of the
    first line that a backup would refuse (a line that holds a line break is one). A source that is not there to remove is
    `not-found`. A change that cannot be written is `failed` with the reason `write`, and nothing changed.
- 2026-12-18: what a Mac's person changes of when it is backed up and how long snapshots are kept, the schedule and the
  retention (`doc/adr/what-the-mac-apps-gain-for-the-next-candidate.md`, point 2; `crates/p-reserve/SPEC.md`, "What a
  person changes of what is backed up"). A Mac's requests, like the entry before; they need no restart. Nothing of a
  decision changes.
  - **`status.settings`** and the topic `settings` gain two parts and four bounds. `schedule`: `{from, revision, every,
    max_age, idle_for, external_power, network, reachable, clamped}`, seconds, `from` `default`, `file` or `person`;
    `idle_for` 0 waits for no quiet moment; `network` and `reachable` are what the Mac asks of the network and the target
    and are not the person's; `clamped` is true where the site's limit is now below the person's `max_age` (or `every`
    above it) and the daemon goes by the limit: the values stay the person's. `retention`: `{from, revision, rules}`, `from`
    `site` (the bundle sets it, it binds), `file`, `person` or `default`; `rules` is an object of `keep_last`,
    `keep_hourly`, `keep_daily`, `keep_weekly`, `keep_monthly`, `keep_yearly` and `keep_within_days`, each a count or
    `"unlimited"`, a rule that is not set absent; `rules` is `null` where the site binds a retention the daemon cannot
    read. `bounds` gains `every_min`, `every_max`, `max_age_max` (the site's `fresh_within` in seconds, the built-in 26
    hours where pledge gives none), `idle_for_max` and `keep_max` (100000), beside `sources_max`.
  - **Requests.** `schedule.set {every, max_age, idle_for, external_power, base}` (seconds), `schedule.reset {base}`,
    `retention.set {rules, base}`, `retention.reset {base}`, each with `base`, the `revision` of the part the front end
    saw; they answer `{schedule: ...}` or `{retention: ...}`, the new part. `retention.preview {rules}` has no `base`
    and answers `{forget, keep}`: how many snapshots of the site's target a prune by `rules` would forget and keep, from
    the repository's snapshot list as a dry run of `prune`; it opens the repository as `snapshots` does and reads no
    contents, so it asks no question of the person, and its errors are those of `snapshots`. Where the daemon is no
    Mac's, all five are `unsupported`.
  - **Refusals.** `bad-request` with `bad-member` (`rules` with a member that is not a rule, a rule that is neither a
    whole number nor `"unlimited"`). `refused` with the reason `set-in-file` (`p-reserve.toml` has a `[schedule]`, or a
    `[site.retention]`), `site-binds` (the bundle sets the retention: it comes before `set-in-file`), `changed` (`base` is
    not the present `revision`; the answer carries the present `settings`) and `out-of-bounds` with `member` `every`
    (below 15 minutes, above 24 hours or above the site's `fresh_within`), `max_age` (below `every` or above the site's
    `fresh_within`), `idle_for` (above 30 minutes) or `rules` (no rule, a rule of 0, a count above 100000); for
    `retention.preview` `out-of-bounds` carries no `member`. A change that cannot be written is `failed` with the reason
    `write`, and nothing changed.
- 2026-12-18: `preserve adopt site [--retire]`, the takeover of an existing repository by adding preserve's own key
  (`crates/p-reserve/SPEC.md`, "Reading a repository", on a Mac's target), is a verb of the command line and has no request on
  this socket: the app's own setup code is deferred, so the person runs it in Terminal at the switch. `can` lists
  nothing for it.
