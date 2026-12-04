---
id: a-hand-over-empties-the-reservations-accounts
title: A hand-over empties the reservation's accounts and keeps its sharees
date: 2026-12-04
status: proposed
---

# A hand-over empties the reservation's accounts and keeps its sharees

## Context

Section numbers are those of `crates/p-lace/SPEC.md`.

A hand-over makes another person the holder of the same reservation (2,
3.3). As built (`Core::hand_over` in `src/ops.rs`) it changes the holder,
removes the new holder from the sharees and keeps everything else: the
other sharees and the reservation's `logins`, the further accounts an
adapter recorded (3.2), for `dcv` the shared desktop account a `start`
with `as` used (10.2).

The `dcv` adapter asks for `handed-over`, and its `reconcile` releases a
seat held by a login that `applied` names and `reservations` do not, and
leaves a seat held by a login that `reservations` name as holder, sharee or
reservation login (10.2, 7.3). After a hand-over from Anna to Ben:

- a desktop Anna runs as herself ends: `anna` is named only in `applied`.
  This is the case 10.2 states ("a hand-over of a resource with a running
  desktop ends the old holder's desktop, and the new holder starts their
  own").
- a desktop Anna runs as the shared account `lab` does not end: `lab` is
  still a login of the open reservation. Ben's `connect` claims `lab` again
  and reaches the same session, with whatever Anna left open in it.
- a desktop the sharee Carl runs as himself does not end, and Carl stays a
  sharee of Ben's reservation, chosen by Anna, not by Ben.

So 10.2's sentence holds for the holder's own login and not for a shared
account, and nothing in the SPEC or an ADR says which a hand-over should do
with the accounts and the sharees. 3.2 says `logins` is "set by an adapter
action, never by the core", which rules out the simplest change without a
decision.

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

### A related point, not decided here

`share` and `unshare` are changes `dcv` does not ask for (`Core::unshare`
calls `changed` with no event). While the row is in step, `applied` moves to
the new state (7.3), so a sharee removed while their desktop runs is named
by neither state: the seat is left and shows as drift (`foreign_holder`,
10.3) with "adopt" for them. This bears on option b below.

### Options for the accounts

| Option | What a hand-over does | What it costs | What it protects |
|---|---|---|---|
| **A. The core empties `logins`** (recommended) | `hand_over` sets `logins` to empty; the reconcile it asks for finds `lab` only in `applied` and releases its seat, as after a release | One line in `hand_over` and its test; 3.2 says "set by an adapter action; a hand-over empties it"; a running shared desktop cannot be passed on: Ben starts his own (as `lab` again if he wants) | Anna's open session; a hand-over ends what the old holder ran, as 10.2 already says and the UI's confirmation shows when `in_use`; the adapter is unchanged |
| **B. The adapter ends it** | `logins` stays; `reconcile` releases a shared-account seat whose claim names a mail of a person no longer holder or sharee | The adapter must read who claimed the seat, from metrics that lag up to a scrape (10.1 keeps the protocol without a read helper), unverified against DCV; `logins` keeps naming an account whose seat ended, so `notice` keeps `lab` in `allowed_logins` (8.1) | The same session as A, less surely |
| **C. As built, written down** | `logins` stays; the running shared desktop passes to the new holder | 10.2's sentence narrowed to the holder's own login; the confirmation says "the shared desktop stays, and the new holder connects into it" | Continuity: a running measurement in a lab account is handed over without a restart. Anna's open session is open to Ben |
| **D. The form asks** | a choice in the hand-over form: end the shared desktops (A) or pass them on (C) | One field in the form, the API (`PATCH reservations/<rid>`) and the command line; the person handing over decides for the receiver; agents cannot hand over anyway (6.1) | Both cases, at the price of a question on every hand-over of a resource with an account |

### Options for the sharees

| Option | What a hand-over does | What it costs | What it protects |
|---|---|---|---|
| **a. Keep them** (recommended, as built) | sharees stay; their own desktops run on | The new holder gets sharees they did not choose; the confirmation lists them; removing one leaves their desktop as drift (the related point above) | Sharees' running work; a sharee's desktop is their own login, so nothing of the old holder reaches the new one through it |
| **b. Drop them** | `shared_with` emptied; the reconcile finds them only in `applied` and releases their seats | Sharees lose running desktops without being asked; the new holder shares again | The new holder's reservation holds only whom they chose |

## Decision

Proposed: A and a.

- A hand-over empties the reservation's `logins` and keeps its sharees
  (except the new holder, as built). The old holder becomes no sharee.
- The reconcile the hand-over asks for then ends every desktop of the old
  holder, as themselves or as a shared account, and leaves the sharees'.
- It belongs in the core's `hand_over`, because `logins` is the register's
  and the adapter only makes the target as the register asks (7.3). The
  `dcv` adapter changes nothing.

Why: it makes 10.2's sentence true for every desktop the old holder ran,
treats a hand-over as a release does for what the old holder used, and
needs no new reading on the host. C is the choice if passing a running
shared desktop on is wanted; then the confirmation must say so.

## Consequences

- 3.2: `logins` "set by an adapter action, never by the core; a hand-over
  empties it".
- 10.2: "a hand-over of a resource with a running desktop ends the old
  holder's desktops, as themselves or as a shared account; the sharees'
  stay".
- The hand-over confirmation says, when `in_use`, that the desktop ends
  and names the sharees that stay.
- `allowed_logins` of `notice` (8.1) loses the shared account at the
  hand-over until the new holder starts as it.
