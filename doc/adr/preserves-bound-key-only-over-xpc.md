---
id: preserves-bound-key-only-over-xpc
title: On a Mac pledge offers preserve its bound key only over XPC with preserve's code signing requirement, and preserve serves its own ssh a private agent socket; agent.sock offers that key to nobody
date: 2026-12-07
status: accepted
---

# On a Mac pledge offers preserve its bound key only over XPC with preserve's code signing requirement, and preserve serves its own ssh a private agent socket; agent.sock offers that key to nobody

Accepted on 2026-12-07 by the mayor, option B, as working out requirement 8
of [`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)
with the operator's own choice for the same finding on the key holder (XPC
with a code signing requirement,
`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:43-46`).
Entered on acceptance: `crates/p-ledge/SPEC.md` sections 3 and 9,
`crates/p-reserve/SPEC.md` on keys, and the backup target record's
`## Corrections` on its hand check `bound_key_serves_only_preserve`.

Sources are `path:line` on procession `agent/main` at `268559a` with the
changes of the commit that adds this draft. Nothing was
built or run. Each point says whether it **works out** an accepted record or
a SPEC (with the place) or is **new**.

## Context

preserve reaches its repository through pledge's SSH agent socket, and
pledge "recognises it by its code signature and offers it its bound key, for
the login to the repository server only" (`crates/p-ledge/SPEC.md:1438-1440`,
`crates/p-reserve/SPEC.md:395-398`). The peer of `agent.sock` is not preserve
but the `ssh` it starts (`p_reserve_core::sftp`, `ssh -s sftp` with
`IdentityAgent`, `crates/p-reserve-core/src/sftp.rs:175`).

**How pledge knows preserve today.** As built, the link that names a program
is the connecting process "unless it is Apple's own, then the nearest link
above that is not" (`crates/p-ledge/SPEC.md:258-260`). `/usr/bin/ssh` is
Apple's, so the name is preserve's parent link,
`signed:<team>:de.c-it-work.procession.preserve`, and its bound key signs
without a dialog (`:207-210`), for a login bound to the session and to the
pinned host key (`:294-299`). That answers how pledge knows preserve.

**What it does not hold.** The chain is read "once, when the connection is
accepted ... A process that `exec`s after it connected, or a connection
another process holds the descriptor of, is named as the program that
connected. ... it is not closed here" (`:271-274`). For preserve's bound key
that is a path: a program of the person forks a child that connects to
`agent.sock` and `exec`s `/usr/bin/ssh` while the program itself `exec`s the
signed preserve, and a third process it forked keeps a copy of the
connection. If pledge reads the chain after both `exec`s, it names preserve,
and the third process gets signatures of the bound key without a dialog for
its own SSH session to the provider. The same holds when the child `exec`s
preserve directly. This is the race the operator's key holder record
describes for a Unix socket (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:16-27`);
not measured on a Mac for `agent.sock`.

What it opens: a login to the person's backup account. The repository
password is a 0600 file of the person
(`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md`, setup step
6), which every program of the person reads, so the program reads every
backup, with what Full Disk Access shields, and can delete them down to the
provider's snapshots. Without preserve no program of the person has that
login. By requirement 8 of
[`mac-apps-from-atticus-behind-the-sockets`](mac-apps-from-atticus-behind-the-sockets.md)
("Nothing rests on the peer's code signature alone; what widens something
has a check of its own") this needs a check. Trust boundary: from any
program of the person's account to the login only preserve may use.

The operator chose for the same finding on the key holder XPC with a code
signing requirement, "the check Apple provides for this"
(`mac-holder-binds-each-request-to-pledge.md:43-46`): libxpc delivers a
message only from a sender that satisfies the requirement, by the audit
token on that message (`:91-99`). The helper record moves that code to a
place pledge and preserve both use
(`crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md`, piece 1).

## Decision

### The options

| Option | What it protects | What it costs |
|---|---|---|
| A. The walk as built, on `agent.sock` | nothing beyond today | nothing; leaves the race above: any program of the person can read and delete the Mac's backups |
| B. preserve's bound key only over XPC; preserve relays its own `ssh`'s agent requests | the bound key from every other program of the person, per message | a Mach service and an XPC listener in pledge's launch agent; a small relay in preserve; the XPC code moved to the shared place first |
| C. A presence check per signature of the bound key | the key, while the person is there | a scheduled backup needs the person at each run; contradicts "a bound key signs without a dialog" (`crates/p-ledge/SPEC.md:210`) |
| D. A key file of preserve's own | nothing: a file of the person is read by every program of the person | the bound key of the SPEC goes |

### The choice

Option B, on macOS, for a release's pledge.

1. **pledge serves bound keys of its team's programs over XPC.** pledge's
   launch agent names one Mach service, `de.c-it-work.procession.pledge.bound`.
   Its listener sets on each connection the requirement of preserve: Apple's
   anchor for a Developer ID, pledge's own team, the identifier
   `de.c-it-work.procession.preserve`, the hardened runtime, as the rule per
   command and peer judges preserve's app (`crates/p-ledge/SPEC.md:889-895`).
   *Works out* `mac-holder-binds-each-request-to-pledge.md:43-46`, `:91-99`;
   the service is *new*.
2. **What it carries.** Each XPC message is one SSH agent request as preserve's
   `ssh` sent it, and the answer the reply; the connection is one agent
   connection whose program is `signed:<team>:de.c-it-work.procession.preserve`.
   Section 3 of pledge's SPEC holds unchanged on it: only a user
   authentication is interpreted, bound to the session and to the bound
   key's host key; a forwarded connection is refused. On it pledge offers
   only that program's bound keys, no shared key. *Works out*
   `crates/p-ledge/SPEC.md:201-210`, `:292-300`.
3. **`agent.sock` offers that key to nobody.** On a release's pledge, a
   bound key whose program is a `signed:` name of pledge's own team is never
   offered on `agent.sock`; a request for it is refused without a dialog,
   with the reason in the record. Bound keys of other programs stay as
   section 3 has them, with the race of `:271-274` named. *New.*
4. **preserve relays only its own `ssh`.** For each `ssh` it starts,
   preserve binds a socket in a directory of its own, mode 0700, and gives
   that path as the `IdentityAgent`. It accepts on it only a peer whose
   `LOCAL_PEERPID` is the process id of that `ssh` while preserve has not
   reaped it: no other process can hold that id then, and Apple's `ssh`
   under `-F /dev/null` starts no program that could inherit the
   connection. Every other peer is dropped. It reads frames by their length
   (at most 256 KiB), interprets nothing and holds no key. *New*; changes
   "contains no SSH agent" in `crates/p-reserve/SPEC.md:395` to "holds no
   SSH key and interprets nothing of the agent protocol".
5. **Development forms.** A pledge that is not a release's keeps
   `agent.sock` for every bound key, as its rule per command and peer keeps
   every command (`crates/p-ledge/SPEC.md:903-905`), and says so at its
   start. On Linux preserve uses a key file or any agent socket, unchanged
   (`crates/p-reserve/SPEC.md:384`).

### Hand checks on a Mac

By the operator, on the commit it is run on, recorded with property, date,
commit, macOS version and result.

- `bound_key_not_on_agent_sock`: with preserve's bound key made, `ssh -i`
  of its public half through `agent.sock` to the account is refused without
  a dialog, and the record names why.
- `bound_service_serves_only_preserve`: a program of the team under another
  identifier, and an unsigned one, send an agent request to the service;
  neither is answered. preserve's backup logs in.
- `exec_after_connect_is_not_preserve`: a program connects to the service
  and `exec`s the signed preserve while a copy of the connection stays with
  it; the first request is refused (the holder's exec finding, on this
  service).
- `relay_answers_only_its_ssh`: while preserve runs a backup, another
  process of the person connects to the relay's socket and is dropped.

### Pieces to build, in order

1. After the helper record's piece 1 (the XPC code in the shared place):
   pledge's Mach service, its listener with the requirement, the agent
   connection over it, and the refusal on `agent.sock`; tested on Linux
   against the model of libxpc the holder uses.
2. pledge's launch agent names the Mach service (with the piece that makes
   `pledge serve` a launch agent).
3. preserve's relay and its XPC client, used by the SFTP backend on macOS.
4. The hand checks above, in the hand script of preserve's first backup and
   restore.

## Consequences

- On a Mac preserve's bound key is used only by the signed preserve, judged
  on every message; the race of `crates/p-ledge/SPEC.md:271-274` stays open
  for bound keys of other programs and for shared keys, as named there.
- On acceptance, `crates/p-ledge/SPEC.md:1438-1440` and
  `crates/p-reserve/SPEC.md:395-398` say "over pledge's XPC service" in
  place of "through the SSH agent socket", and
  `doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md`, hand
  check `bound_key_serves_only_preserve`, points here.
- preserve's backup on a Mac waits on pledge's launch agent and the XPC
  code's move; until then the bound key is offered on `agent.sock` as built.
- Not a question to the operator: B works out requirement 8 with the
  operator's own choice for the same finding. Option A would be a risk only
  the operator can accept.

## Corrections

- 2026-12-07: the context says the helper record moves the XPC code "to a
  place pledge and preserve both use", and piece 1 waits on "the XPC code in
  the shared place". That place is the Rust module `p_ermit::xpc`
  (`crates/p-ermit/src/xpc.rs`), with `connect`, `serve` and a model of
  libxpc for tests on Linux; the Swift listener of pledge's key holder did
  not move and stays the holder's own (the helper record's correction of
  the same date). pledge's Mach service of point 1 runs in `pledge serve`,
  which is Rust, so its listener is `p_ermit::xpc::serve` with preserve's
  requirement, and it is tested against that model. What piece 1 waited on
  is there. The decision is unchanged.
- 2026-12-07: point 1 says the listener's requirement holds "the hardened
  runtime". It cannot: the requirement language has no term for it
  (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md`, "What
  identifies pledge"). The requirement XPC judges on each message, by the
  token the message was sent with, is Developer ID of pledge's team, the
  identifier `de.c-it-work.procession.preserve`, and none of the three
  entitlements that let code in. preserve's hardened runtime is a property
  of how preserve is signed, as the holder record's Q1 a has it for pledge:
  the release signs preserve with it and `ci/package/sign-mac.sh` stops on a
  signature without it. As built, pledge also reads the signature of the
  connection's process by its process id before each request
  (`crates/p-ledge/src/bound_service.rs`); that reading refuses a sender
  without the hardened runtime only while that sender is still the process
  under the id. A sender that `exec`s preserve after its requests were
  delivered passes it, so it is no check of the sender. The known limit is
  the holder's: a copy the team's identity signs under preserve's identifier
  without the hardened runtime lets code in, and with it the bound key. The
  decision is unchanged.
- 2026-12-07: point 5 keeps its development form for a build from the
  checkout only. Whether a pledge or a preserve is a release's is built into
  it: a release's pledge whose own signature does not close its sockets does
  not serve, and a release's preserve whose signature does not read as one, or
  any preserve whose signature cannot be read, is given no `agent.sock`
  (`a-release-build-never-takes-the-development-form`). The decision is
  unchanged.
