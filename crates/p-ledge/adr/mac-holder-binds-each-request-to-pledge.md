---
id: mac-holder-binds-each-request-to-pledge
title: On a Mac the key holder checks pledge's audit token on each request, taken when the request was sent, since the token of a socket's peer does not hold against exec
date: 2026-12-03
status: proposed
---

# On a Mac the key holder checks pledge's audit token on each request, taken when the request was sent, since the token of a socket's peer does not hold against exec

## Context

The accepted
[`mac-holder-answers-only-an-allowed-caller`](mac-holder-answers-only-an-allowed-caller.md)
decides that the key holder answers only pledge, identified by the audit
token of the process that connects (the operator's Q1 a and Q2,
2026-12-03). It rests on the token being taken at `connect`, so that a
connection made before an `exec` names no running code; its hand test, step
7, is the evidence before the check is trusted.

Apple's published XNU (tag `xnu-12377.1.9`, commit
`f6217f891ac0bb64f3d375211650a4c1ff8ca1ea`), read by the builder of the check
and by the designer, does not hold that (that ADR, "Corrections"):

- `getsockopt(LOCAL_PEERTOKEN)` takes the process id that last bound,
  listened, accepted, connected, sent, received or polled on the peer's
  socket, and gives the audit token of whatever runs under that id at the
  moment of the call (`bsd/kern/uipc_usrreq.c` lines 900-935,
  `bsd/kern/uipc_socket.c` lines 400-423).
- An `exec` keeps the process id and changes the process version
  (`bsd/kern/kern_exec.c` lines 7096-7105). A token whose version is not the
  process's current one is refused where the kernel checks code by token
  (`bsd/kern/kern_proc.c` lines 3588-3595).

So a program X of the account forks a child C; C connects (or only reads or
polls the connection) and `exec`s the signed pledge with arguments that keep
it running, the connection closed on `exec`; X keeps its copy, starts the
holder with the listening socket, and the holder names pledge and answers X.
Checking again on each request does not close it: X can stop the holder
with `SIGSTOP`, have a child send and then `exec` pledge, and continue the
holder. `LOCAL_PEERUUID` binds nothing either: it is the Mach-O UUID taken
when the id last changed, and a program can carry pledge's UUID in its own
binary. Over a Unix socket the source offers no identity of the sender
taken at the time it sent.

What the accepted decision still gives: a program that connects as itself
is refused, whatever it is signed with; that closes the path the hand check
showed on 2026-12-01 ([`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md),
attack 16) for a program that does not run pledge's binary. What it does not
give: a program that runs pledge's binary in its own child gets every key
that does not ask, without pledge's ceilings. So section 3.3 of that page
and [`../SPEC.md`](../SPEC.md) section 8 cannot say "answers only pledge" of
it, and the condition the draft
[`city-mail-as-a-procession-service`](../../../doc/adr/city-mail-as-a-procession-service.md)
sets for raising the automatic ceiling (its roll-out step 9) is not met by
it.

What the kernel does take at the time of sending is the audit trailer of a
Mach message: the sender's token, with its process version, for each
message. XPC's check of a peer's code signing requirement rests on it. A
message sent by C before its `exec` carries C's old version and is refused;
a message X sends carries X's token. This is read from Apple's documentation
and headers as the designer knows them, not from the tag above and not run.

The decision of the operator that stands: only pledge, no list, ever (Q2).
This draft asks only how the holder knows that a request comes from pledge.

### The options

| Option | What it costs to build | What it protects | What it leaves open |
|---|---|---|---|
| a. Keep the check as built and name the gap | the pages only: built, not shown; attack 16 says what is left; step 7 of the hand test shows the gap | a program that connects as itself | any program of the account that runs pledge's binary in a child gets every key that does not ask, without pledge's ceilings; the automatic ceiling of a service such as city mail is not raised |
| b. **Each request over a Mach message, the sender's token in its trailer**: pledge starts the holder as today and hands it a Mach port; the holder takes requests only as Mach messages, asks the kernel for the audit trailer, and checks that token, per request, with the check already built | the transport of [`../doc/holder-protocol.md`](../doc/holder-protocol.md) section 2 changes once more on the Mac (the bytes of version 1 move into message bodies); Mach IPC in pledge (Rust, unsafe calls, a crate such as `mach2` or own bindings) and in the holder (Swift); the fake and the test tool follow; how the port reaches the holder at its start is not verified (it must not be the bootstrap port, which the holder needs for the keychain) | the token the kernel stamps on each message when it is sent: a request from X carries X, a request sent before an `exec` names no running code | a fault in pledge itself (it gets every key); our own handling of the trailer, and of the port's rights |
| c. XPC with a peer code signing requirement (the accepted ADR's Q1 b) | the holder becomes an XPC service started by `launchd` (a service of pledge's bundle or a launch agent the package installs, two of them for the two holders), the protocol's framing moves into XPC messages, pledge calls `libxpc` from Rust (blocks, dispatch queues); the most change | the same as b, through Apple's own interface for exactly this check | as b without our own trailer handling, plus `launchd`'s lifecycle in place of pledge's start of the holder |

A binding of the holder to pledge over the existing Unix socket that holds
against `exec` was looked for and not found: the peer's id, token and UUID
all come from the last process id (above). Having pledge call the keychain
itself, without a holder, would let the keychain's own check do it, but it
undoes the accepted
[`mac-process-split`](mac-process-split.md) and is not offered.

## Decision

Proposed, for the operator: which of a, b and c.

### The designer's recommendation

b. It keeps what the operator decided (the audit token, only pledge) and
moves the token to where the kernel takes it per request; pledge keeps
starting the holder, the bytes of version 1 stay, and the check of the token
already built stays as it is, only its source changes. c is Apple's own
check, but it costs a `launchd` service per holder and `libxpc` from Rust,
and changes who starts the holder. The first step of b is a spike on a Mac,
the operator's: does the port reach the holder at its start, and does a
message sent before an `exec` come with a token the check refuses. If the
port cannot be handed over that way, c is the fallback.

## Consequences

### Of each option

| | a | b | c |
|---|---|---|---|
| Hand test, step 7 of the accepted ADR | shows `version 1` by the source; it is run as the demonstration of the gap, and the check stays not trusted | rewritten for messages: the unsigned tool sends a request, becomes the signed one by `exec`, and the holder refuses; runs on the build that lands b | as b, over XPC |
| Raising the automatic ceiling (city mail, roll-out step 9) | not raised for any service while the gap stands; the city mail draft must say so before it is accepted | possible after the operator's hand test of b and the second hand check of step 9 | as b |
| `keys-on-a-mac.md` 3.3, `SPEC.md` section 8 | "answers a program that connects as itself only if it is pledge; not against a child that runs pledge" | "answers only pledge", once shown | as b |
| What is built now (the socket, the token check) | stays as the whole | the token check stays; the socket transport is replaced on the Mac; the holder in files keeps the socket or follows, to be decided in the build | the token check is replaced by XPC's; the socket goes on the Mac |

Until the operator decides, the check stays built, not shown, and no
automatic ceiling is raised on its strength.

### Not verified

Nothing here was run. The XNU statements are read from the tag above; that
the XNU of the macOS in use behaves the same was not checked. That a Mach
message's audit trailer carries the sender's token with its process version
at the time of sending, that XPC's peer requirement rests on it, and how a
port is handed to a child at its start are read from Apple's documentation
and headers as the designer knows them, not from the source and not on a
Mac. The cost of b and c is the designer's estimate, not measured.
