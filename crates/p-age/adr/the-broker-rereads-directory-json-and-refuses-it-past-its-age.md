---
id: the-broker-rereads-directory-json-and-refuses-it-past-its-age
title: The broker rereads directory.json once a minute and refuses it past directory_max_age_seconds; extend, resume and the hold come later
date: 2026-12-03
status: accepted
---

# The broker rereads directory.json once a minute and refuses it past directory_max_age_seconds; extend, resume and the hold come later

## Context

On a site with a directory, `directory.json` is written by a job beside the
broker every 300 seconds (`doc/approvals.md`, section 7, "group memberships
at the broker"; the job is fundament's). The broker built for stage 2 reads
the file once, at start (`src/config.rs`, `assemble`, `Site::load`). Its
specification says a valid file that arrives later "is taken without a
restart once `page load` exists" (`SPEC.md`, "What `page load` reads", at
start), and lists as stage 3, not built: `page-sync`, the setting
`directory_max_age_seconds` with the reason `directory-stale`,
`page directory extend` and `resume`, and the register's `directory_hold`.

So a file written every 300 seconds changes nothing in a running broker, and
a file the job stopped writing is never refused. Restarting the broker on
every change was considered and not taken: a restart loses the requests that
wait and the answers held (they are never on disk), and without an age rule
a person disabled during a directory outage stays admitted for as long as the
outage lasts.

What is already decided, and holds unchanged here:

- Each file is read and checked on its own and replaces its predecessor when
  it is valid in itself; a file refused on its own faults leaves the file the
  broker holds standing (`SPEC.md`, "What `page load` reads").
- The broker decides from the intersection of the two files, computed at
  load; a person who is in the site file and not active gets no sign-in and
  no clearance (ibid.).
- No usable directory data is one state, whatever the cause: no standing and
  no clearance for anyone, a pledge let in and told `not-ready` with the
  reason `directory`, a new request refused `directory-stale` and not held, a
  request already held kept to its deadline, an approval that comes back
  refused `directory-stale` and logged `approval-lost:directory-stale`,
  blocks and withdrawals working, `page status` exit 5 (`SPEC.md`, "What it does",
  check 2a and the broker's own certificate; `doc/approval-connections.md`, the reason
  `directory-stale`: "from stage 3 also: the file is older than the site
  allows").
- Without the setting `directory_max_age_seconds` the file does not age
  (`SPEC.md`, "What `page load` reads", stage 2). On a local site the file
  changes only with a converge, so the setting is left unset there.
- The broker's settings are JSON, one object, an unknown member refused
  (`doc/approvals.md`, section 10); `waiting_per_agent` is in the
  configuration file, not in the site file (`SPEC.md`, the stage-2 site
  file, point 3).
- An administrator may prolong a stale `directory.json` with
  `page directory extend`: decided by the owner, recorded in the fundament
  approvals note (`doc/fundament-approvals-note.md` at commit 6b1b860, the
  table "Decided, open", and its section "Freshness"), which since left the
  tree.
- Stopping someone at once is `page block` (`doc/approvals.md`, section 10).
  The age rule is a bound on a failing sync, not the way to stop a person.

The pieces the broker needs are built: readiness is computed at each use
from `not_ready(now)` (`src/core.rs`), and the sweep (every second) tells
connected pledges once when readiness ends and sends the standing and what
waited when it returns (`track_readiness`). The certificates the broker
carries are read again by the sweep at most once a minute when their
directory changed, and a connected pledge whose set changed is sent a new
standing (`reload_certificates`). A service rereads its TLS pair every 60
seconds and keeps the one in use when a new one is refused
(`doc/approvals.md`, section 10).

## Decision

### 1. A changed file is taken by the sweep, without a restart and without a verb

- The sweep looks at `directory.json` at most once every 60 seconds, as it
  does for the certificates. When the file differs from what was last looked
  at (its metadata: device, inode, size, modification time), it is read with
  the usual file checks and checked on its own, as at start.
- **Valid**: the view is recomputed from the site file the broker holds and
  the new directory, and replaces the old view in one step, for the
  connection side and the core alike (both hold the view today). The
  certificates' view and the status conditions follow the new view.
- **Refused, missing or unreadable**: the view the broker holds stands and
  goes on ageing. One line on standard error with the reason, once per
  change of the file, not once a minute.
- No admin verb is needed and the writer gets no right on the broker: it
  writes a file by rename, as today. `page load`, when it comes, may say
  "look now"; it is not needed for this.
- The site file is not reread in this cut. It changes with a converge of the
  broker's host, which restarts the broker as today. Rereading it is
  `page load`.

### 2. What a new view changes, for whom

The rules are those of check 3 and of the standing, applied to a view that
can now change while the broker runs:

- A connected pledge whose person's groups changed is sent a new standing
  (the standing carries `groups`), as for a changed set of certificates.
- A connected pledge whose person is **no longer enabled** (not in `active`)
  is closed with the error a sign-in of that person gets now (`signin`).
  Its next sign-in is refused as today. A link is a sign-in that lasts; a
  person with no sign-in holds none.
- **An approval that comes back is given a clearance only if its person is
  enabled at that moment.** Otherwise it is answered `refused` `person` and
  logged `refused:person`, as an approval by a blocked key is. A held answer given again already checks
  this (`recheck`); the first delivery does not, since in stage 2 the view
  never changed while the broker ran. This is the one change of a rule
  already written: "no clearance" for a person not active
  (`SPEC.md`, "What `page load` reads") must hold at the moment of the
  clearance.
- Requests waiting for a person no longer enabled stay held to their
  deadline and end `expired` as any request whose pledge does not connect.
  New requests are refused `person` by check 3, as today.
- A person who becomes enabled can sign in; nothing else changes for them.
- The audit log gets one line `directory-loaded:as_of=T` for each view taken
  after start, and the line `directory-sets:names=N,groups=N,empty=N` when
  those sets change (the specification already promises the second with
  `page load`).

### 3. The age: `directory_max_age_seconds` in the configuration file

- An optional member of the broker's configuration file, beside
  `waiting_per_agent`: an integer from 60 to 31536000 (one year). Below 60 a
  file could age out before the sweep has looked at its successor; the upper
  bound keeps the arithmetic plain. Absent: the file does not age, as today.
  The broker has no default of its own; the value is the site's.
- The age of the held file is now minus its `as_of`. Past the setting the
  broker has **no usable directory data**: the state of check 2a with the
  reason `directory`, toward services `directory-stale`, exactly as with no
  file at all (Context). It is judged at each use, so the state begins on
  the second the file ages out; the sweep tells connected pledges once.
- The state ends when a valid file with a newer `as_of` is taken: the sweep
  sends the standing and what waited, without a new sign-in (built).
- A valid file is taken even if its `as_of` is earlier than the held file's
  ("replaces its predecessor when it is valid in itself"); it then ages from
  its own `as_of`.
- `page status` gives the condition line `directory-stale` with `as_of`, the
  age and the setting, and exits 5, beside `directory-none` for no file. Code
  5 keeps its one meaning.
- `page check` refuses a setting outside its bounds.
- **An older release** refuses a configuration file that carries the member
  (an unknown member: `src/config.rs`, `deny_unknown_fields`): `page check`
  fails and `page serve` does not start. The writer of the configuration
  renders the member only for a release that knows it.

### 4. Not in this cut: `page directory extend`, `resume` and `directory_hold`

They stay as decided in principle (Context) and follow as a cut of their
own. They need the register's `directory_hold`, and a member added to the
register is a new register `v` (`SPEC.md`, "What it keeps", the register's
`v`), so they cost a change of the register's form, a reader of both forms
and an administrator's verb with its record of who extended. The first cut
without them is safe only if the value of the setting leaves time to repair
a failed sync before every approval of the site stops (below).

### 5. The value the site sets: 259200, three days (fundament's, for its model)

Decided by the operator on 2026-12-03, with the acceptance of this decision:
`directory_max_age_seconds` is **259200**, three days, which is neither of the
two values proposed below. The broker still has no default; fundament renders
the value. Monitoring uses its general means and nothing of its own: the sync
is a job of the model, so its last run and last success are watched and the
general job alert covers a sync that stops; the age of the file as the broker
sees it (`page status`) comes from a collector the service type registers, with
an alert well before the limit.

The two values that were proposed:

| | (a) 86400, one day (the fundament note) | (b) 900, three sync intervals (the builder of the sync job) |
|---|---|---|
| a person disabled in the directory while the sync fails | can approve up to a day, unless blocked | up to 15 minutes |
| a sync or directory outage | approvals go on for a day; the age monitor fundament plans warns after 600 seconds | after about 10 minutes, no approval at the site until the sync recovers |
| extend, resume, hold | may follow later | needed in the same cut, or an administrator's only way out is a configuration change and a restart, which drops what waits |
| what it protects | the site's work during an outage of an outside system | the bound on a removal that missed `page block` |

The draft recommended (a) with extend as the next cut: while the sync works, a
removal reaches the broker within 300 seconds plus at most 60; the age rule only
bounds a failing sync; and a leaver is stopped at once by `page block` in any
case. (b) would make every outage of an outside system an outage of every
approval, and would pull a register change into the first cut. With three days,
extend, resume and the hold may follow later, as with (a); a person disabled in
the directory while the sync fails can approve for up to three days unless
blocked.

## Consequences

- fundament may write `directory.json` every 300 seconds and set the
  setting on a directory site once a broker release with this cut is the
  release its sites run; until then directory sites stay refused by
  fundament, as today.
- No restart for a membership change: waiting requests and held answers
  survive it.
- A dead sync shows first as an ageing file (the site's monitoring) and,
  past the setting, as `page status` exit 5 with `directory-stale`.
- `SPEC.md` gets, with the build: the reread, the clearance rule at the
  moment of the approval, the closed link, the setting and its bounds, the
  status line; "Not built" keeps extend, resume and `directory_hold`.

## Corrections

- 2026-12-17: Decision 3 says that the state of no usable directory data ends
  "when a valid file with a newer `as_of` is taken". The next bullet, the
  code and `SPEC.md` ("While the broker runs") say that a valid file is taken
  even if its `as_of` is earlier than the held one's, and that the state ends
  when a valid file young enough (inside `directory_max_age_seconds` from its
  own `as_of`) is taken: read "newer" as "valid and young enough". The Context
  says the broker "reads the file once, at start": that is the stage-2 build
  this decision replaces, not the build that has it.
