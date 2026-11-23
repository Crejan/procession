# The daemon's socket protocol

*Explanation.*

How a front end (the command line, `preserve-gui`, a later web view) talks to
`preserve serve`: the transport, the messages, state and events, jobs, and
whose paths are named. The decisions are
`preserve-jobs-outlive-their-connection` and
`preserve-serves-only-its-own-uid`.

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
  `too-large`, `refused` (a rule said no), `shutting-down`.
- `event`: `{"type":"event","subscription":"<id>","seq":n,"topic":"...", ...}`.

**No engine text on the wire.** There is no `detail`: the engine's own words
(rustic quotes paths and repository data) go to the daemon's log only,
escaped and cut (`p_ermit::text::escape_clipped`, 512 characters). A name or
a path in an answer is the escaped form of its bytes
(`p_ermit::text::escape_bytes`), and a record that holds one says
`"escaped": true`.

**Codes per meaning, no nouns of one platform.** A message says
`permission-missing` with a code, or `snapshot-source-unavailable`, never Full
Disk Access, Keychain, APFS or launchd. Where a front end must name the thing
to the user, the code is per meaning (`source-unreadable-by-policy`) and the
front end words it for its platform.

**Strictness.** The daemon refuses with `bad-request` a request with an
unknown member, an unknown type, a wrong version, or a second object on a
line; the connection stays unless the line was too long. A client ignores
unknown members of answers and events. A change that adds a member or a value
keeps `schema_version`; one that removes or reinterprets a member bumps it.

**`hello`** is the first message from each side. The client gives its name and
`schema_version`; the daemon answers with its `schema_version`, its version
and `can`, the list of what this daemon does (`browse`, `restore`, `backup`,
`prune`, `check`, `verify`, `excludes`, `schedule`, `jobs`, ...). A front end
hides what is not listed. A version the daemon does not speak gets
`error unsupported`, then the close.

**No questions.** The daemon asks the user nothing: the repository password
comes from a file or the platform's secret store, and an SSH key's approval is
p-ledge's. A question, if one is ever needed, takes p-ledge's shape: an event
with an identifier, labelled fields and a deadline, closed with a reason.

## Reading: state first, then events

- `status`: the whole present state in one answer: the daemon, `can`, the
  targets (name, reachable, open or not), the declared pairs with their
  health (`p_reserve_core::health`: level, freshness per pair, last outcome,
  unreadable count, reasons as codes), running and recent jobs, the schedule,
  and `seq`, the number of the last event reflected in it.
- `health`: the same health as `preserve health`, its exit code included.
- `targets`, `sources`, `jobs`, `job {job}`: one list per noun.
- `subscribe {topics:[...]}`, topics `jobs`, `health`, `targets`, `schedule`.
  The answer carries the current `seq`; each later event carries `seq` one
  higher, so a client that asked for `status` ignores older events and sees a
  gap. **An event carries the whole changed object** (a job, a pair's health),
  never a delta: no event is the only carrier of a fact, and a client that
  missed one is right again after the next `status` or the next event about
  the same object.
- Browsing, bound to the connection:
  - `snapshots {target}`: id, time, host, paths, tags, and what is known of
    each snapshot's unreadable count.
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
`restore` destination must be absolute and must not exist unless `overwrite`
is given; the daemon applies the same checks as the command line. The
exclude rules of a source, the prune marker and the schedule are nouns the
daemon owns; their names are set when their unit is built. Until then the
daemon does not list them in `can`, and no front end reads a file instead.
