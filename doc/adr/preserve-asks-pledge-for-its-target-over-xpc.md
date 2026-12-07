---
id: preserve-asks-pledge-for-its-target-over-xpc
title: On a Mac preserve asks pledge for the site's target over XPC with pledge's code signing requirement on the connection, never on control.sock
date: 2026-12-07
status: accepted
---

# On a Mac preserve asks pledge for the site's target over XPC with pledge's code signing requirement on the connection, never on control.sock

Accepted: decided by the mayor, 2026-12-07, option A.

Sources are `path:line` on procession `agent/main` at `fcf79f3` with the
changes of the commit that adds this draft. Nothing was built or run for the
draft. Where it names preserve's app it follows
[`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md),
accepted after the draft was written. Each
point says whether it **works out** an accepted record or a SPEC (with the
place) or is **new**.

## Context

On a Mac preserve takes its one target, `site`, from pledge's
`backup.target` just before it opens the repository, in the daemon and on
the command line
(`crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md:74-81`).
The question is asked on `control.sock`
(`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:126-140`,
`doc/adr/what-widens-on-preserves-socket.md:173-184`). pledge judges the
peer of `control.sock` by its code signature
(`crates/p-ledge/SPEC.md:920-933`); no record says how preserve judges who
answers.

**What is open.** pledge's sockets lie in its socket directory, which a
program of the person can choose for the programs it starts (`--socket-dir`,
`crates/p-ledge/SPEC.md:1258`, and the environment) and can write itself: the
directory is the person's. A program of the person can start the signed
preserve with an environment of its own, or bind `control.sock` while pledge
is not running, and answer `backup.target` with a server of its own. That
server needs no key from preserve: it can accept any login. The repository
password is a 0600 file of the person
(`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:176-184`),
which the program reads. preserve then copies what Full Disk Access shields
to that server, which is what the target record exists to prevent: the
mayor's bound of 2026-12-06, "must not be possible at all" without the
person's yes (`crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md:44-48`).
The host key the answer names is the server's own, so the pinned
`known_hosts` (`crates/p-reserve-core/src/sftp.rs:10-13`) pins the wrong
server. A socket directory taken from the system rather than the
environment narrows the first way and leaves the second.

What is protected: the person's files under Full Disk Access. From whom: any
program of the person's account. Path: the answer to preserve's question for
its target. Trust boundary: from the person's account to what only the
site's tagged bundle may name.

**What the project has for this.** The operator chose XPC with a code
signing requirement on the peer, "the check Apple provides for this"
(`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:43-46`).
The call works on the client side too
(`:120-121`), and the operator's Mac showed it on 2026-12-04: "A sender
refused the answer of a listener under another identifier" (`:144-145`, step
8). preserve already sets the requirement of the server it talks to on its
root helper (`crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md:137-141`).
`p_ermit::xpc::connect` sets a requirement on the connection before anything
can be sent (`crates/p-ermit/src/xpc/mac.rs:116-152`), and pledge serves a
Mach service of its launch agent since the bound key record
(`doc/adr/preserves-bound-key-only-over-xpc.md:90-97`; `crates/p-ledge/SPEC.md:213-232`).

## Decision

### The options

| Option | What it protects | What it costs |
|---|---|---|
| A. `backup.target` over a Mach service of pledge, preserve setting pledge's requirement on the connection | the target from every program of the person, on each message, whatever environment preserve starts with and whether pledge runs; no socket path takes part | a second Mach service and listener in pledge's launch agent; preserve's client of it; the records' "on `control.sock`" changes |
| B. `control.sock`, and preserve judges the code signature of the socket's peer | nothing sound: a peer read by process id or at connect time is judged once, before it can `exec` or hand on its descriptor; the race of the holder record (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:16-27`) in the other direction | a reading of the peer's signature in preserve |
| C. As the records say, the risk accepted | nothing | breaks the mayor's bound of 2026-12-06; a risk only the operator can accept |

### The choice

Option A, on macOS, for a release's preserve. *Works out* the target record's
point 2 and the mayor's bound with the operator's choice for the same kind
of finding; the service is *new*.

1. **pledge serves the target over its own Mach service.** pledge's launch
   agent names a second Mach service, `de.c-it-work.procession.pledge.target`.
   Its listener sets on each connection the requirement of preserve's engine
   (Developer ID of pledge's team, the identifier
   `de.c-it-work.procession.preserve`), and reads the connection's process as
   the bound key service does before it serves (`crates/p-ledge/SPEC.md:221-230`).
   One message is one request, `backup.target`, without arguments; the reply
   is the reply `control.sock` gives (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:126-133`),
   `no-backup` included. Anything else ends the connection. Not on the bound
   key service: that one carries SSH agent requests only (`crates/p-ledge/SPEC.md:228-230`),
   and a parser for one protocol stays out of the other. *New.*
2. **preserve asks only there, with pledge's requirement.** A release's
   preserve (its own signature names a team, `p_ermit::xpc::own_team`) asks
   `backup.target` only over that service, by `p_ermit::xpc::connect` with
   the requirement `developer_id_requirement(team, "de.c-it-work.procession.pledge")`.
   It opens no socket and reads no path for it. A reply from a server the
   requirement does not hold of, or no service, ends the verb `failed` with
   that cause, as an absent answer does today
   (`crates/p-reserve/adr/on-a-mac-preserve-backs-up-only-to-the-sites-target.md:80-81`).
   *Works out* that point; the client is *new*.
3. **`control.sock` no longer admits the daemon.** On a release's pledge,
   `de.c-it-work.procession.preserve` may call no command of `control.sock`.
   *Narrows* `crates/p-ledge/SPEC.md:930-932` and point 5.3 of
   `what-widens-on-preserves-socket`; on acceptance both get the sentence
   under `## Corrections` that names this record, and so does point 4 of the
   backup target record for the daemon. preserve's app keeps its three
   commands there (below, "The app's questions").
4. **The bound key's relay sets pledge's requirement too.** preserve's XPC
   client of `de.c-it-work.procession.pledge.bound`
   (`doc/adr/preserves-bound-key-only-over-xpc.md:111-120`) connects with the
   same requirement as point 2. A server that is not pledge could only refuse
   or sign with a key the account does not hold, since the host key comes
   from point 2, but the call takes a requirement anyway. *Works out* that
   point.
5. **Development forms.** A preserve whose signature names no team asks
   `control.sock` as built and says so on its standard error at each such
   question; a release's preserve never does. A pledge that is not a
   release's has no Mach service, so a release's preserve against it ends
   `failed` with the cause named. *Works out*
   `doc/adr/preserves-bound-key-only-over-xpc.md:121-125`.
6. **Known limit**, the holder's: code the team's identity signs under
   pledge's identifier without the hardened runtime passes the requirement
   (`doc/adr/preserves-bound-key-only-over-xpc.md:185-202`, its correction).

### The SSH identity of the site's target

The builder's choice is confirmed, with one setting named. No record gives
the daemon the bound key's public half: `backup.target` carries none
(`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:126-130`),
and the daemon may ask nothing else. So for the target `site` preserve's
`ssh` gets `IdentityFile=none` and `IdentitiesOnly=no`, and takes its keys
from the agent alone; with `IdentitiesOnly=yes` and no identity file it
would offer no key of the agent (`ssh_config(5)`, `IdentitiesOnly`, as read
in OpenSSH 10.0 on the guest; Apple's `ssh` not read). `none` loads no key
file, so no key of the person's `~/.ssh` is offered, which keeps
`crates/p-reserve-core/src/sftp.rs:17-19`. What the agent offers is pledge's
choice: over the bound key service only preserve's bound keys
(`doc/adr/preserves-bound-key-only-over-xpc.md:98-105`), each fixed to the
pinned host key. Linux targets keep their named identity. Until the relay
piece the agent socket is pledge's `agent.sock`; a release's pledge refuses
the bound key there (`crates/p-ledge/SPEC.md:213-217`), so a release's Mac
logs in only once the relay is built. A false `agent.sock` can make the
login fail and nothing more: the host key is pinned from point 2 and the
account accepts only the installed key.

### The app's questions and the person's yes

Which other question of preserve to pledge on a Mac rests on who answers:

- **The person's yes** for `ls`, `restore` (and, as drafted, `check` and
  `verify`) is not asked of pledge. preserve asks macOS for the device
  owner's authentication in its own process, and macOS draws it
  (`doc/adr/what-widens-on-preserves-socket.md:131-139`,
  `crates/p-reserve/SPEC.md:254-260`). No socket, no other answerer: not
  this weakness.
- **preserve's app** asks pledge on `control.sock` `status`, `keys.list` and
  `backup.target`, and finds the socket the same way. It makes no key and
  shows no key line: pledge makes the bound key at its setup and sends the
  public half to the site in the enrolment request
  ([`a-macs-backup-key-travels-in-the-enrolment-request`](a-macs-backup-key-travels-in-the-enrolment-request.md),
  option D), which answers what the draft left open about setup step 4. What
  a program in pledge's place tells the app is shown only, nothing of it is
  sent anywhere, and the daemon asks again itself over XPC. This record
  leaves the app on `control.sock`.

### Hand checks on a Mac

For the one session at the second release candidate, by the operator,
recorded with property, date, commit, macOS version and result. What only a
Mac shows: that libxpc on the client side refuses a reply from a listener
the requirement does not hold of when that listener holds pledge's own name
in the session (the operator's step 8 showed another name), and that
Apple's `ssh` takes agent keys with `IdentityFile=none`. About 10 minutes,
within preserve's first backup and restore.

- `backup_target_only_from_pledge`: with pledge's launch agent booted out, a
  launch agent of the person's own, unsigned and once signed by the team
  under another identifier, serves `de.c-it-work.procession.pledge.target`
  and names a local server; `preserve snapshots site` ends `failed` with the
  requirement as the cause and connects to nothing. preserve started with
  `TMPDIR` at a directory holding a `control.sock` of a program asks pledge
  regardless. With pledge back, the backup logs in.
- `target_service_serves_only_preserve`: a program of the team under
  another identifier and an unsigned one ask the service; neither is
  answered.

### Pieces to build, in order

1. pledge: the Mach service of point 1 in the launch agent's property list,
   its listener on `p_ermit::xpc` with preserve's requirement, and the
   daemon's admission on `control.sock` removed on a release's pledge;
   tested on Linux against the model of libxpc.
2. preserve: the seam that asks `backup.target` (point 2 and 5), and the
   relay's requirement of point 4; `IdentityFile=none` for `site`. Tested on
   Linux against a model of the service, with the platform as a parameter.
3. The hand checks above, in the hand script of preserve's first backup and
   restore.

## Consequences

- On a Mac the site's target reaches preserve only from the signed pledge,
  judged on each message; no file, environment or socket path takes part.
- The darwin archive with preserve's engine waits on pieces 1 and 2.
- On acceptance: the `## Corrections` of
  `on-a-mac-preserve-backs-up-only-to-the-sites-target` (point 2: "from
  pledge's `backup.target` over pledge's Mach service"),
  `what-widens-on-preserves-socket` (point 5.2 and 5.3) and
  `a-mac-gets-its-backup-target-from-the-site-bundle` (point 4 for the
  daemon); `crates/p-ledge/SPEC.md` sections 3 and 7 and
  `crates/p-reserve/SPEC.md:285-292` name the service.
- Not a question to the operator: A works out the mayor's bound with the
  operator's own choice for the same kind of finding. C would be a risk only
  the operator can accept.

## Corrections

- 2026-12-07: point 5 speaks of "a preserve whose signature names no team".
  That is only a build from the checkout whose signature was read: whether a
  preserve is a release's is built into it, and a release's preserve whose own
  signature does not read as a release's, or any preserve whose signature
  cannot be read, asks nobody and opens no socket of pledge's
  (`a-release-build-never-takes-the-development-form`). The decision is
  unchanged.
