---
id: a-release-build-never-takes-the-development-form
title: On a Mac a release's pledge and preserve know from their build that they are a release's, and stop where their own signature does not read as one; only a build from the checkout takes the development form
date: 2026-12-07
status: accepted
---

# On a Mac a release's pledge and preserve know from their build that they are a release's, and stop where their own signature does not read as one; only a build from the checkout takes the development form

Accepted on 2026-12-07 by the mayor, option B with A, as working out the
release's closed form, the bound key record's point 3, the target record's
point 5 and the rule to fail closed on unreadable credentials; the two checks
on Linux are durable. Entered on acceptance: `crates/p-ledge/SPEC.md`,
`crates/p-reserve/SPEC.md` and the `## Corrections` of the two records.

Sources are `path:line` on procession `agent/main` at `eb848c5`; the
builder's branch of the target service is named as `ae45336`. Nothing was
built or run. Each point says whether it **works out** an accepted record or
a SPEC (with the place) or is **new**.

## Context

Three programs read their own code signature on a Mac and choose a form by
it:

- **preserve** asks `p_ermit::xpc::own_team()`
  (`crates/p-ermit/src/xpc/mac.rs:81-114`, called at
  `crates/p-reserve/src/site.rs:466`). With a team it takes the release's
  form: the relay to pledge's bound key service (`site.rs:244-249`) and, on
  `ae45336`, `backup.target` over pledge's target service. With `None` it
  takes the development form: `agent.sock` and, on `ae45336`,
  `control.sock`. `own_team` gives `None` for a signature without a team,
  and also when `SecCodeCopySelf` or `SecCodeCopySigningInformation` fails
  (`mac.rs:86-87`, `:95-96`) or the team does not read as a string
  (`:103-112`). `Relay::new` gives `None` for a team that is no team, and
  `login` then takes `agent.sock` as well
  (`crates/p-reserve-core/src/relay.rs:89-95`).
- **pledge** reads its own process by id (`crates/p-ledge/src/serve.rs:258-262`,
  `crates/p-ledge/src/code_identity.rs:318-330`). Where that gives nothing,
  `Rules::for_release` has no team (`crates/p-ledge/src/control_rules.rs:158-165`)
  and `control.sock` admits every program of the person for every command
  (`:186`); `agent.sock` then offers preserve's bound key
  (`crates/p-ledge/src/agent_conn.rs:61-65`). Its key holder service asks
  `own_team` too and refuses without a team
  (`crates/p-ledge/src/holder_service.rs:141-144`); that is a second read,
  not the one the rules take.
- **preserve's snapshot helper** and its client refuse without a team
  (`crates/p-reserve-core/src/snapshot/daemon.rs:17`,
  `crates/p-reserve-core/src/snapshot/client.rs:34`). They fail closed and
  are not part of this question.

The records decide what the release's form protects: a release's pledge
admits only its own team on `control.sock` (`crates/p-ledge/SPEC.md:931-943`)
and offers preserve's bound key on no socket
(`doc/adr/preserves-bound-key-only-over-xpc.md:106-110`); a release's
preserve asks its target over XPC and "never" on `control.sock`
(`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:114-117`,
proposed). They define a release's program by its signature
(`crates/p-ledge/SPEC.md:931`, `:944-946`) and say nothing of a signature
that cannot be read. Peer credentials that cannot be read are refused
(`crates/p-ledge/SPEC.md:916-921`).

**What is open.** A release's program whose own read fails falls into the
development form. For preserve that is the path the target record closes: a
`control.sock` of a program of the person answers `backup.target`, and
preserve copies what Full Disk Access shields to that program's server
(`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:28-44`). For
pledge it opens `control.sock` and the bound key on `agent.sock` to every
program of the account. Whether a program of the person can make the read
fail (resource limits on a process it starts, a launch agent of its own
that runs `/usr/local/bin/pledge serve` while pledge's is booted out) is not
known and cannot be tried on the guest.

What is protected: the person's files under Full Disk Access, and pledge's
keys. From whom: any program of the person's account. Path: the program's
read of its own signature, which decides its form. Trust boundary: from
what the person's account can do to a process it starts, to the form only
the signed release may take.

**What the project has for this.** pledge already knows from its build
whether it is a release's: `ci/package/package.sh` builds the package form
into it (`crates/p-ledge/build.rs:17-56`, `crates/p-ledge/src/package_form.rs:24-28`,
`ci/package/package.sh:255-270`, `:311-313`), "and does not start without
them" (`package_form.rs:1-7`). The operator's reasoning there is the same:
what a program of the account can change must not turn a release's
protection off.

## Decision

### The options

| Option | What it protects | What it costs |
|---|---|---|
| A. The builder's: `own_team` tells "no team" from "could not be read"; preserve stops on the second | a read that fails with a status | rests on macOS giving success without a team only for code that has none; that cannot be shown, only tried; leaves pledge's own read as it is |
| B. The form comes from the build; the signature only confirms it. A build that `package.sh` made as a Mac release stops where its own signature does not read as a release's | the release's form whatever the read gives: no result of a call decides it | one value built into preserve, as into pledge; a check at each start |
| C. As built, the risk accepted | nothing | breaks the target record's "never" and the bound key record's point 3; a risk only the operator can accept |

### The choice

B, with A's reading as its form. *Works out* the release's form of
`crates/p-ledge/SPEC.md:931-943`, the bound key record's point 3 and the
target record's point 5 with the package form's own reasoning; the value in
preserve is *new*.

1. **The form is built in.** preserve, like pledge, is built by
   `ci/package/package.sh` with a value that says it is a Mac release's
   (the same condition as pledge's package form, `package.sh:255-259`); a
   build from the checkout has none. A release's program never takes the
   development form. *New* for preserve; pledge has it.
2. **A release's program stops where its signature does not read as one.**
   A release's preserve whose `own_team` gives no team, for whatever cause,
   or a team `Relay::new` cannot take, ends every verb that would ask pledge
   `failed`, naming its own signature as the cause; it opens no socket for
   it. A release's pledge whose own read gives no `Rules` team does not
   serve: it ends at its start with one line on its standard error, as a
   package form without its holder does. Which of the two causes it was
   does not matter: neither is a release's form. *Works out* the records
   above.
3. **`own_team` says why.** It returns a result with three cases: a team;
   read, and no team; not read, with the status. The development form is
   taken only for "read, and no team" of a build without the value of
   point 1; "not read" ends the verb in either build. How the two are told
   apart: a non-success status of `SecCodeCopySelf` or
   `SecCodeCopySigningInformation`, or a team that is there and does not
   read as a string, is "not read"; success with a dictionary that holds no
   `kSecCodeInfoTeamIdentifier` is "no team". That success is what macOS
   gives for unsigned and ad hoc code is Apple's documented behaviour as
   recalled, not read on the guest (no SDK here); under point 2 the
   release's safety does not rest on it. *New*, the builder's proposal.
4. **What a build from the checkout keeps.** Unsigned or ad hoc: the
   development form as the records have it (`crates/p-ledge/SPEC.md:944-946`,
   `doc/adr/preserves-bound-key-only-over-xpc.md:121-125`, the target
   record's point 5), with its line on the standard error. Signed by the
   team from the checkout: the form its signature gives, as today, so the
   hand scripts that sign checkout builds keep working. Such a build holds
   Full Disk Access only where the operator grants it on a machine of their
   own; named, not closed.

### Hand checks on a Mac

For the one session at the release candidate, by the operator, recorded
with property, date, commit, macOS version and result. What only a Mac
shows: what the two calls return for a team-signed, an ad hoc and an
unsigned program, and under a low limit of open files. About 5 minutes,
within preserve's first backup.

- `release_never_takes_the_development_form`: the release's `preserve
  snapshots site` started from a shell with `ulimit -n` set low (the
  script picks the value at which the release's preserve can still start)
  either backs up through pledge's services or ends `failed` naming its
  own signature; it never connects to `control.sock` or `agent.sock`. The
  same for `pledge serve` started by hand under that limit with pledge's
  launch agent booted out: it serves with closed rules or does not start.
- `checkout_build_reads_as_no_team`: an ad hoc build of preserve from the
  checkout says the development form on its standard error, not "could not
  be read".

### Checks on Linux, for the mayor to name durable or not

- `release_build_never_takes_the_development_form` (preserve and pledge):
  with the release value built in and the reading modelled as "no team" and
  as "not read", no socket of the development form is opened and the verb
  or the start fails with the cause.
- `unread_signature_is_not_no_team` (p-ermit): a non-success status gives
  "not read".

### Pieces to build, in order

1. p-ermit: `own_team` as point 3.
2. preserve and pledge: the value of point 1 (`build.rs`, `package.sh`),
   and point 2 in `site.rs` and `serve.rs`; the checks above against the
   model, with the platform and the build's form as parameters. On the
   builder's branch of the target service or after it.
3. The hand checks above, in the hand script of preserve's first backup.

## Consequences

- On a Mac no call result and nothing the person's account does to a
  process decides that a release's pledge or preserve takes the development
  form; at worst it stops.
- On acceptance: `crates/p-ledge/SPEC.md:944` reads "a build from the
  checkout, or one signed otherwise" without a release's; the target
  record's point 5 and the bound key record's point 5 get the sentence
  under `## Corrections` that names this record; `crates/p-reserve/SPEC.md`
  names the built-in value.
- Not a question to the operator: B works out the closed release's form the
  records decided, by the package form's own reasoning; failing closed
  where the input of a security decision cannot be read is the one answer.
  C would be a risk only the operator can accept.
