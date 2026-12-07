---
id: what-widens-on-preserves-socket
title: On preserve's socket only reading a repository's contents and setting a target widen; the first needs the person's yes on a Mac, the second takes the target from pledge, and the peer rule stays the daemon's own uid
date: 2026-12-07
status: accepted
---

# On preserve's socket only reading a repository's contents and setting a target widen; the first needs the person's yes on a Mac, the second takes the target from pledge, and the peer rule stays the daemon's own uid

Accepted on 2026-12-07 by the mayor, as working out requirement 8 of
[`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)
with the answer of
[`control-sock-client-holds-no-decision`](../../crates/p-ledge/adr/control-sock-client-holds-no-decision.md)
and [`preserve-serves-only-its-own-uid`](../../crates/p-reserve/adr/preserve-serves-only-its-own-uid.md):
reading a repository's contents on a Mac needs the person's yes (device owner
authentication, one yes per connection for at most 30 minutes), a target
comes from pledge, the peer rule stays the daemon's own uid, no restore over
existing files.

## Context

Requirement 8 of the apps record: "Nothing rests on the peer's code signature
alone; what widens something has a check of its own"
(`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:55-56`). preserve's
protocol page admits a peer of the daemon's own uid
(`crates/p-reserve/doc/socket-protocol.md:18-21`) and names no request as
widening. The accepted record behind that rule says "Nothing over the socket
widens what that user can do without it"
(`crates/p-reserve/adr/preserve-serves-only-its-own-uid.md:29`).

That holds where every program of a user can do what preserve does. It does
on Linux: the repository password is a 0600 file of the user and the SSH
identity a key file or any agent socket (`crates/p-reserve/SPEC.md:337-338`).
It does not on a Mac, where preserve's code signature carries grants that
other programs of the same user lack:

- **Full Disk Access**, granted to preserve and checked before a run
  (`crates/p-reserve/SPEC.md:310`, `:341`;
  `crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md:155-164`). A daemon started by launchd is judged by macOS as itself, so it
  reads what macOS shields (Mail, Messages, Safari, the protected folders)
  and copies it into the repository.
- **The bound key**: pledge "recognises it by its code signature and offers
  it its bound key, for the login to the repository server only"
  (`crates/p-ledge/SPEC.md:1244-1247`, `:174-177`). Another program of the
  person gets no login to the repository.

Any program of the person reaches preserve's socket. A request that hands that
program a repository's contents, or that points preserve's copying at a place
the program chooses, lets it use those two grants. So on a Mac the sentence of
`preserve-serves-only-its-own-uid.md:29` is wrong; a correction is entered
there. The helper's record, as drafted, named the same path as "left open,
from accepted decisions"; with requirement 8 accepted, it is not left open
but needs a check.

The peer's code signature cannot be that check on preserve's socket: over a
Unix socket the kernel gives no identity of the sender taken when it sent, so
a program that has a child connect and then `exec` a signed program is taken
for it (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:16-27`),
and a peer's process and path are "information for a record, never what a
decision rests on" (`crates/p-ermit/src/peer.rs:12-16`). pledge's own socket
settled the same question: what only takes something away needs no more than
the socket, and what widens needs the person's yes in a dialog the client does
not draw (`crates/p-ledge/adr/control-sock-client-holds-no-decision.md:33-41`).

This record concerns preserve and pledge, so it lies in `doc/adr/`. The
backup target record, as drafted, let preserve's app hand the daemon a
target's values over the socket (its setup step 7) and accepted that another
program of the person can hand it another target, since the bound key gives
that target no login. A target that is a local path needs no login; this
record changed that step, and the backup target record was accepted with it.

## Decision

Each point says whether it **works out** an accepted record or a SPEC (with
the place) or is **new**. "Widen" means: a peer gets, or makes preserve do,
what that peer could not get or do as its user without preserve.

### 1. The requests, judged one by one

| Request | Widens? | Why | Its check of its own |
|---|---|---|---|
| `status`, `health`, `targets`, `sources`, `jobs`, `job`, `subscribe`, `attach`, `unsubscribe` | no | names, outcomes, times and counts, what the ledger already gives a local user (`crates/p-reserve/SPEC.md:187-189`) | none |
| `snapshots {target}` | no | ids, times, the configured source paths and tags: the configuration, not a file of a source | none |
| `ls`, `stat`, later `find`, `read` | **on a Mac, yes** | names and bytes from the repository, which holds what Full Disk Access shields and is reached with the bound key | the person's yes (point 3) |
| `restore` | **on a Mac, yes**, as `read` | it writes those bytes where the peer can read them | the person's yes (point 3) |
| `restore` over existing files | **yes**, everywhere | it replaces the person's present files with older ones; on a Mac also where the peer could not write | not offered (point 4) |
| a new or changed target | **yes**, everywhere preserve reads more than its peer | preserve copies every source to it, so a target the peer names is a copy for the peer | the target comes from pledge, never from the peer (point 5) |
| `backup`, `check`, `verify` | no | they do to the configured target what the schedule does; nothing comes back but codes and counts | none |
| `cancel {job}` | no | it only ends something | none |
| `prune` | no | it forgets only by the configured retention, then prunes (`crates/p-reserve/SPEC.md:283-284`), what the automatic retention after a backup does anyway (`:313`); the peer names no snapshot and no rule | none |
| a changed retention rule | no, it only takes away | a shorter retention removes history; against a Mac that is taken over the history rests on the provider's snapshots of the account (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md`, decision 6) | none; not a request in this version (point 6) |
| a changed exclude rule | no | an added rule copies less, a removed one copies more to the same target; neither gives the peer a byte | none; the change is shown (point 6) |
| a changed schedule | no | a stopped schedule ages the pair, which `health` reports | none |
| `reprovision` | no | it initialises a repository only where it is proven absent (`crates/p-reserve/SPEC.md:285-286`, `:298`), at the configured target, and returns nothing | that proof, already the verb's |

*Works out* `doc/adr/mac-apps-from-atticus-behind-the-sockets.md:55-56` with
`crates/p-ledge/adr/control-sock-client-holds-no-decision.md:39-41` (what
only takes away needs no more than the socket); the judgement of each row is
*new*.

### 2. The peer rule: the daemon's own uid, now and later

The peer rule stays as accepted: the uid read from the kernel at accept is the
daemon's own (`crates/p-reserve/adr/preserve-serves-only-its-own-uid.md:20-23`).
It does not change when pledge knows a program by its code signature
(`crates/p-ledge/SPEC.md:233-278`, "Who a program is"): preserve's socket admits and refuses by no
signature, because a Unix socket carries none soundly (Context). Nothing on
this socket rests on a signature; what widens rests on point 3 or point 5.
*Works out* `preserve-serves-only-its-own-uid.md:20-23` and
`mac-holder-binds-each-request-to-pledge.md:16-27`; that pledge's
recognition does not enter this socket is *new*.

Until pledge knows a program by its code signature, pledge offers preserve no
bound key and admits it to no command of `control.sock`
(`crates/p-ledge/SPEC.md:885-905`, `:275-277`). In that time a Mac's target is
only what the person writes into preserve's configuration
(`crates/p-reserve/SPEC.md:248-252`), and point 5's request answers
`unsupported`. Point 3 holds from the first build on a Mac, because Full Disk
Access does not wait on pledge. *Works out* the order of the two SPECs.

### 3. Reading a repository's contents on a Mac needs the person's yes

1. **What.** On macOS, the first of `ls`, `stat`, `find`, `read` or `restore`
   on a connection asks the person. Until the yes, the request waits; with
   it, it is served. *New.*
2. **How long.** The yes holds for that connection until it closes, and at
   most 30 minutes; the next such request after that asks again. A `restore`
   job accepted under a yes runs to its end, as any job
   (`crates/p-reserve/adr/preserve-jobs-outlive-their-connection.md:25-29`).
   *New* (the number).
3. **Who draws the prompt.** The daemon asks macOS for the device owner's
   authentication (Touch ID, or the login password), with a fixed reason
   naming what is asked and the targets. macOS draws it; no front end does.
   The peer's program path from `p_ermit::peer` is shown as information, not
   decided on. This is a seam of the daemon in Swift or Objective-C, as the
   SPEC allows per seam (`crates/p-reserve/SPEC.md:355-358`). *Works out*
   `crates/p-reserve/doc/socket-protocol.md:69-72` and
   `doc/adr/mac-apps-from-atticus-behind-the-sockets.md:48-50` (a front end
   can decline and never approve); the seam is *new*.
4. **What the front ends see.** The question is an event in the shape the
   page names: an identifier, labelled fields (`asks`: `browse`; `targets`),
   a deadline of 60 seconds, closed with a reason (`approved`, `declined`,
   `timed-out`, `connection-closed`). Every front end sees it (requirement 7,
   `:53-54`); a front end may answer `decline {question}`, and there is no
   request that approves. A declined or timed-out question ends the waiting
   request with `refused`. *Works out* `socket-protocol.md:69-72`.
5. **The command line too.** On macOS, `preserve ls` and `preserve restore`
   ask the same yes before they open a repository, so that a program that
   starts the signed preserve does not get past it
   (`crates/p-reserve/SPEC.md:242-247`). *New.*
6. **On Linux** nothing is asked: there the peer holds what preserve holds
   (Context). *Works out* `preserve-serves-only-its-own-uid.md:29` where it
   is right.

### 4. No restore over existing files

The socket has no `overwrite`. A restore's destination is absolute and does
not exist, or is an empty directory, as on the command line: "A restore never
overwrites or deletes" (`crates/p-reserve/SPEC.md:253-256`). The page's
"must not exist unless `overwrite` is given"
(`crates/p-reserve/doc/socket-protocol.md:155-156`) contradicts the SPEC and
its own "the same checks as the command line" (`:156`); when this record is
accepted that phrase goes. Restoring over a file stays what the person does by
hand after a restore beside it. *Works out* `SPEC.md:253-256`.

### 5. A target comes from pledge, never from the peer

1. **No request carries a target's values.** No request of the socket adds a
   target or changes a target's `repository`, host, user, path, port, host
   key or password file. *New*; replaces step 7 of the setup flow in
   `doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md`, where the
   app handed the values.
2. **One request without values: `target.from-site`.** The daemon itself asks
   pledge `backup.target` on `control.sock`
   (`a-mac-gets-its-backup-target-from-the-site-bundle.md`, decision 3) and takes
   what pledge kept from the tagged bundle. preserve keeps no copy of those
   values: it asks pledge again before each run, so a setup again reaches
   the next run and nothing a program of the person writes is used in their
   place. The request answers `no-backup` where pledge keeps none, and
   `unsupported` until pledge admits preserve (point 2). *New.*
3. **The peer rule on `control.sock` widens for the daemon by that command.**
   The daemon, as preserve's app already is, is admitted for `backup.target`
   only. It reads what the site sent and widens nothing, as the backup target
   record judges for the app (its decision 4). *Works out* that point.
4. **Targets the person writes** stay in preserve's configuration
   (`crates/p-reserve/SPEC.md:248-252`), read under its owner and mode rules
   (`:180-185`); the socket only lists them.

### 6. Retention, excludes and the schedule

- **Retention** is the configuration's; this version has no request that
  changes it (the page's `can` names none,
  `crates/p-reserve/doc/socket-protocol.md:62-67`). A later request that
  changes it only takes away and needs no check of its own; it is shown as
  the excludes are. *Works out* `SPEC.md:313`.
- **Excludes and the schedule** stay short requests (`socket-protocol.md:103-105`).
  `status` gives each source's exclude rules and the time of their last
  change, and a change is an event to every front end, so a narrowing that
  another program made is seen. *Works out* requirements 2 and 7
  (`mac-apps-from-atticus-behind-the-sockets.md:41-43`, `:53-54`); the time
  of the last change is *new*.

### What the page gains with this record

Entered on acceptance in `crates/p-reserve/doc/socket-protocol.md`, with the date:
under "Transport", after the peer, a paragraph "What widens" that points to
this record and names the requests of point 3 and point 5; under "No
questions", the question of point 3 and `decline {question}`; under "Paths
and stores", the `overwrite` phrase removed (point 4); `target.from-site` in
the list of requests and in `can`.

### Hand checks on a Mac, by property

None has run; each on the commit it is run on, by the operator, recorded with
property, date, commit, macOS version and result.

- `browse_asks_the_person_from_a_launch_agent`: preserve run by its launch
  agent, asked `ls` by a program in Terminal: macOS shows the prompt; without
  the person's yes the request ends `refused`; with it, it is served.
- `no_front_end_approves`: while a question is open, a second client sends
  every request it has; none is served under the question, and `decline`
  closes it.
- `command_line_asks_too`: `preserve ls` started by another program asks the
  same yes before it opens the repository.

### Pieces to build, in order

1. The page's correction (above), with the daemon.
2. The judgement of point 1 in the daemon: the requests of point 3 behind the
   question on macOS, no `overwrite`, no target values.
3. The prompt seam on macOS and the question event; the command line's use
   of it.
4. `target.from-site` and its admission on `control.sock`, after pledge knows
   a program by its code signature.

## Consequences

- On a Mac, Full Disk Access and the bound key no longer pass to every
  program of the person through preserve's socket; browsing costs the person
  one Touch ID per connection and half hour.
- A Mac backs up to the site's target only while pledge runs and keeps the
  bundle's `backup`; a run without it is `failed` with pledge's code as its
  cause.
- Not decided here: preserve's configuration is a file of the person on a
  workstation (`crates/p-reserve/SPEC.md:180-185`), so a program of the
  person can write a target into it without the socket. The draft
  [`on-a-mac-preserve-backs-up-only-to-the-sites-target`](../../crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md)
  answers it.
- Not decided here: how pledge knows preserve when the peer of `agent.sock`
  is the `ssh` preserve starts. The draft
  [`preserves-bound-key-only-over-xpc`](preserves-bound-key-only-over-xpc.md)
  answers it.
- Entered on acceptance: the helper record's bullet on what any program of
  the person reads through preserve points here, and the backup target
  record's step 7 and its bullet "Within the person's own user" are replaced
  by point 5.
- No question to the operator. Every point works out requirement 8, which
  the owner accepted, with the answer pledge's socket already gives. The one
  choice the operator would own is the other way: to accept that any program
  of the person reads a Mac's backups through preserve, without a check; that
  would change point 3 only.

## Corrections

- 2026-12-07: point 5.4 ("Targets the person writes stay in preserve's
  configuration") holds on Linux only. On a Mac a `[[target]]` in the
  configuration is refused at load and preserve has one target, `site`,
  whose values come from pledge before every verb that opens a repository:
  [`on-a-mac-preserve-backs-up-only-to-the-sites-target`](../../crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md),
  accepted 2026-12-07. The two drafts the Consequences name as "Not decided
  here" are accepted on 2026-12-07, that one and
  [`preserves-bound-key-only-over-xpc`](preserves-bound-key-only-over-xpc.md).
  The decision is unchanged.
- 2026-12-07: point 1, the row for `backup`, `check`, `verify` ("nothing
  comes back but codes and counts") is wrong for two of them. `check` in text
  output writes the engine's findings to stderr, which name files and
  directories of a damaged repository
  (`crates/p-reserve/src/maintain.rs:308-310`); `verify` prints the path of
  the file of a tree it read back (`crates/p-reserve/src/maintain.rs:446-450`,
  `:474-478`), and of a dump source restores the dump into the configured
  `scratch` and runs the configured command on it
  (`crates/p-reserve/SPEC.md:668-679`). The command line's `reprovision` of a
  dump source also restores into `staging` and runs `stop` and `load`
  (`:637-656`); the row for `reprovision` stays right for the daemon, whose job
  makes the repository only (`:666-667`). What follows on a Mac is the draft
  [`on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`](../../crates/p-reserve/adr/on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask.md),
  proposed. The decision is unchanged.
- 2026-12-07: points 5.2 and 5.3 no longer say how the daemon asks: it is not
  admitted for `backup.target` on `control.sock`, and asks over pledge's Mach
  service `de.c-it-work.procession.pledge.target` instead:
  [`preserve-asks-pledge-for-its-target-over-xpc`](preserve-asks-pledge-for-its-target-over-xpc.md),
  accepted 2026-12-07. `target.from-site` answers `unsupported` where pledge
  does not admit the daemon there. That a target comes from pledge and never
  from the peer is unchanged.
