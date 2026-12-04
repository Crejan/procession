---
id: a-hand-over-keeps-the-shared-accounts-and-clears-the-sharees
title: A hand-over keeps the reservation's shared accounts and clears its sharees
date: 2026-12-04
status: accepted
---

# A hand-over keeps the reservation's shared accounts and clears its sharees

## Context

Section numbers are those of `crates/p-lace/SPEC.md`.

A hand-over makes another person the holder of the same reservation (2,
3.3). As built when this was asked, `Core::hand_over` in `src/ops.rs`
changed the holder, removed the new holder from the sharees and kept
everything else: the other sharees and the reservation's `logins`, the
further accounts an adapter recorded (3.2), for `dcv` the shared desktop
account a `start` with `as` used (10.2).

The `dcv` adapter asks for `handed-over`, and its `reconcile` releases a
seat held by a login that `applied` names and `reservations` do not, and
leaves a seat held by a login that `reservations` name as holder, sharee or
reservation login (10.2, 7.3). A sharee never starts a desktop under their
own login: `start`'s `as` offers the holder's login and the reservation's
shared accounts only, so whoever shares a reservation shares the desktop.
After a hand-over from Anna to Ben:

- a desktop under Anna's own login ends: `anna` is named only in `applied`.
- a desktop under the shared account `lab` does not end: `lab` is still a
  login of the open reservation. Ben's `connect` claims `lab` again and
  reaches the same session, with whatever Anna left open in it.
- Anna's sharee Carl stayed a sharee of what is now Ben's reservation,
  chosen by Anna, not by Ben: Carl could start a desktop as `ben` and
  connect into Ben's session under Ben's own login.

10.2 said that a hand-over of a resource with a running desktop ends the old
holder's desktop, which held for the holder's own login and not for a shared
account, and nothing said which a hand-over should do with the accounts and
the sharees.

What is protected: Anna's open session in the shared account (open
applications, unsaved work, anything logged in there), from the next
holder. Path: Ben's `connect` runs the seat protocol's claim helper for
`lab` on the host (10.1, 10.2), which mints a token for the session that
runs. Boundary: from one person to another through an account both may
use. A shared account's files are shared by nature: anyone who holds the
workstation may `start` as `lab` (`as` takes its choices from the
settings, 7.2). What a hand-over adds is the running session, which a
release does not pass on: after a release `lab` is named only in `applied`
and its seat is released.

### The unshare

`share` and `unshare` are changes `dcv` does not ask for (`Core::unshare`
calls `changed` with no event). An unshare calls no adapter: a desktop a
sharee starts runs as the holder or as a shared account of the reservation
(`start`'s `as`), so it stays with the reservation, and the removed sharee
can no longer start or connect. A seat under the removed sharee's own login,
which only a path outside place makes, is then named by neither state and is
drift (10.3).

### Options for the accounts

| Option | What a hand-over does | What it costs | What it protects |
|---|---|---|---|
| **A. The core empties `logins`** (the draft's proposal) | `hand_over` sets `logins` to empty; the reconcile it asks for finds `lab` only in `applied` and releases its seat, as after a release | One line in `hand_over` and its test; 3.2 says "set by an adapter action; a hand-over empties it"; a running shared desktop cannot be passed on: Ben starts his own (as `lab` again if he wants) | Anna's open session; a hand-over ends what the old holder ran |
| **B. The adapter ends it** | `logins` stays; `reconcile` releases a shared-account seat whose claim names a mail of a person no longer holder or sharee | The adapter must read who claimed the seat, from metrics that lag up to a scrape (10.1 keeps the protocol without a read helper), unverified against DCV; `logins` keeps naming an account whose seat ended, so `notice` keeps `lab` in `allowed_logins` (8.1) | The same session as A, less surely |
| **C. As built, written down** (decided) | `logins` stays; the running shared desktop passes to the new holder | 10.2's sentence narrowed to the holder's own login; the confirmation says "the shared desktop stays, and the new holder connects into it" | Continuity: a running measurement in a lab account is handed over without a restart. Anna's open session is open to Ben |
| **D. The form asks** | a choice in the hand-over form: end the shared desktops (A) or pass them on (C) | One field in the form, the API (`PATCH reservations/<rid>`) and the command line; the person handing over decides for the receiver; agents cannot hand over anyway (6.1) | Both cases, at the price of a question on every hand-over of a resource with an account |

### Options for the sharees

| Option | What a hand-over does | What it costs | What it protects |
|---|---|---|---|
| **a. Keep them** (as built then) | sharees stay | The new holder gets sharees they did not choose, who may start a desktop under the new holder's own login and connect into it | The sharees' access to a running desktop under a shared account |
| **b. Drop them** (decided) | `shared_with` emptied | A sharee loses the access without being asked; the new holder shares again | The new holder's reservation, and the session under their own login, holds only whom they chose |

## Decision

C and b, decided by the operator on 2026-12-04, in two answers.

The accounts:

> Q1: C, keep it as built and write it down. In my words: it is the task of
> Anna to see that nothing private is open in the lab session for Ben. Ben
> gets no access to the private session of Anna: the desktop under her own
> login ends with the hand-over, as built. What is open under a shared
> account like lab is the responsibility of its users. So SPEC 10.2 says: a
> hand-over ends the desktops of the old holder under the own login of the
> holder; a desktop under a shared account of the reservation goes on and
> passes to the new holder.

The sharees:

> Q1: b, answer of the operator 2026-12-04: a handover clears the sharees;
> the new holder shares again if wanted. This replaces the a I sent earlier
> for the operator, which I had derived from line C without these facts.

- A hand-over keeps the reservation's `logins`. A desktop under the old
  holder's own login ends; a desktop under a shared account of the
  reservation goes on and passes to the new holder.
- A hand-over clears the sharees. The new holder shares again if wanted.

## Consequences

- `Core::hand_over` empties `shared_with` and leaves `logins` (3.2, 3.3).
  The `dcv` adapter changes nothing.
- What is open in a shared account at a hand-over is open to the new holder.
  That is the responsibility of the account's users.
- A former sharee can no longer start or connect, and `allowed_logins` of
  `notice` (8.1) loses them unless something else names them.
- The hand-over confirmation, shown while the resource is in use, says that
  the holder's own desktop ends, that a desktop under a shared account stays
  and the new holder connects into it, and names the sharees who lose their
  share.
