---
id: mac-holder-answers-only-an-allowed-caller
title: On a Mac the key holder answers only a caller on an allowlist of code signatures that only pledge changes, with a presence check
date: 2026-12-03
status: proposed
---

# On a Mac the key holder answers only a caller on an allowlist of code signatures that only pledge changes, with a presence check

## Context

The key holder answers whichever process speaks to it on its standard input
([`../doc/holder-protocol.md`](../doc/holder-protocol.md) section 2), and the
keychain's access list names the holder, not pledge
([`../doc/holder-for-a-mac.md`](../doc/holder-for-a-mac.md), "How it is made").
So a program of the person's account that starts the holder itself gets
signatures of the keys that do not ask, without pledge and without its
ceilings; the hand check shows it with the test tool (that page, step 14:
three signatures "at once; no prompt, no dialog").
[`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md) section 3.3 rests an
automatic approval on "only pledge can read the handle", which is then not
true of the holder's answers.

The operator decided on 2026-12-03 (recorded in
[`../../../doc/adr/city-mail-as-a-procession-service.md`](../../../doc/adr/city-mail-as-a-procession-service.md),
"The key holder's parent process: a, widened"): the holder accepts only a
parent on an allowlist of code signatures, by default pledge alone; later
pledge's Mac GUI can add to it. The list is guarded like the keys: a change
only through pledge with a presence check, never a file another program of
the account can write. This draft gives the details. One of them needs the
operator again, because it changes what "parent" means (Q1 below).

### What a parent's signature is worth on macOS

Read, not run (see "Not verified"):

- The pipes on the holder's standard input and output carry no identity. The
  kernel says who the parent is (`getppid`), never who holds the other end
  of a pipe.
- A check of the parent by its process id (`SecCodeCopyGuestWithAttributes`
  with `kSecGuestAttributePid`) checks the code that runs under that number
  at the moment of the check. A program X of the account can fork a child C
  that keeps X's pipes, have C start the holder, stop the holder with
  `SIGSTOP` (a program of the same account may), make C `exec` the signed
  pledge with arguments that keep it running and the pipes closed on exec,
  and let the holder go on with `SIGCONT`. The holder's parent is then pledge,
  signed and with the hardened runtime, and X holds the pipes. Checking the
  parent again later does not help: it stays pledge. **So a parent check,
  however exact the requirement, does not tell who speaks to the holder.**
- What the kernel does attest is the peer of a Unix domain socket:
  `getsockopt(LOCAL_PEERTOKEN)` gives the audit token of the process that
  connected. An audit token carries a process version besides the process
  id; Apple documents it as the way to name a process that survives neither
  the reuse of its number nor, as XNU's sources read, an `exec`.
  `SecCodeCopyGuestWithAttributes` with `kSecGuestAttributeAudit` takes such a
  token, and `SecCodeCheckValidity` checks the running code against a
  requirement. A connection made by C before its `exec` names a process that
  no longer exists: the check finds no code and refuses.
- `SPEC.md` section 11 lists "who a program is, from its code signature" as
  open for `control.sock` as well; nothing in the project checks a peer's
  signature yet. The holder's check of its own signature
  (`mac/src/real/OwnSignature.swift`) is the only signature check that is
  built, and it is the model for this one.

### The options

#### Q1. What the holder identifies

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| **a. The process that connects**, over a listening socket pledge hands the holder as its standard input (below) | the transport of `holder-protocol.md` section 2 changes; pledge's side is a Unix socket in Rust's standard library; the test tool does what pledge does | the identity the kernel attests for the one channel requests arrive on, taken at connect | a fault in the token's handling by the system; a program on the list (it gets what pledge gets) |
| b. The same check over XPC, with a peer code signing requirement set on the connection | the holder becomes an XPC service started by `launchd`, the protocol's framing moves into XPC messages, pledge calls `libxpc` from Rust; the most change | the same, through Apple's own interface for exactly this check | as a, plus `launchd`'s lifecycle in place of pledge's |
| c. **The parent**, by process id, checked at the start and again until the end | the least: one check in the holder | a program that starts the holder and stays itself | the `exec` above: any program of the account still gets the keys that do not ask. Section 3.3 stays untrue; a row in the attack table must say so |

A standard input that is one end of a `socketpair` (cheaper than a: no path)
was not chosen: whose token the kernel reports for a socket pair, and when
it is taken, is not documented that the designer found.

**Recommendation: a.** It keeps pledge as the one that starts the holder and
keeps the protocol's bytes; it checks the channel, not a relative.

#### Q2. When the list can grow, and by whom

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| **a. L8 builds the built-in entry only** (pledge); the stored list and its two operations come with the Mac GUI, entries of the holder's own team only | nothing until the GUI | in L8 no program can be added, so nothing can add itself | the GUI's need waits for the GUI |
| b. L8 builds the stored list too, own team only | two operations, a keychain item, hand checks, all before anyone uses them | the same as a, earlier | the stored list's own gap (below), from L8 on |
| c. As a, but entries of any team | as a | as a | a program of any developer that the person admits gets every key that does not ask, without pledge's ceilings |

**Recommendation: a.**

## Decision

Proposed. Q1 a and Q2 a are written out here; if the operator decides
otherwise, this section is written again.

### The channel

```mermaid
sequenceDiagram
    participant P as pledge serve
    participant H as key holder
    participant X as another program of the account
    P->>P: listening socket in a fresh directory, mode 0700
    P->>P: connect to it; the listener is pledge itself (LOCAL_PEERPID)
    P->>P: remove the path and the directory
    P->>H: start, the listening socket as standard input
    H->>H: accept the queued connection, read its audit token
    H->>H: same uid, code on the list, hardened runtime, valid, not debugged
    H-->>P: protocol version 1 on this connection
    X->>H: a connection of its own (a holder X started, or the window before the path is gone)
    H-->>X: closed, nothing written; the reason on standard error
```

- **pledge** makes a listening Unix socket in a directory it creates for it
  (mode 0700), connects to it, checks that the listener is its own process,
  removes the path and the directory, and starts the holder with the
  listening socket as standard input. After that no path leads to the
  socket. pledge's standard output to the holder is not used.
- **The holder** accepts connections on its standard input. For each it
  reads the peer's audit token and checks it (below). The first connection
  that passes is served, by protocol version 1 as it stands; from then on the
  holder accepts no other. A connection that does not pass is closed without
  a byte, and the reason goes to standard error. The holder touches the
  keychain only after a connection has passed. A standard input that is no
  listening socket ends the holder with status 2, before the keychain.
- **pledge's end** sees a refusal as an end of file before the version
  reply: the holder does not start, and `SPEC.md` section 8 already stops
  the start then.

### What identifies an allowed caller

An entry is a **team** and an **identifier**. A caller passes when all hold,
each read from the running process through its audit token:

1. its effective and real uid are the holder's own;
2. its code satisfies `anchor apple generic and certificate
   leaf[field.1.2.840.113635.100.6.1.13] exists and certificate
   leaf[subject.OU] = "<team>" and identifier "<identifier>"` for an entry
   on the list (a Developer ID Application certificate of that team, that
   identifier): `SecCodeCheckValidity` on the code the token names;
3. the system holds the running code valid, it runs with the hardened
   runtime, it is not ad-hoc signed and not debugged (the dynamic status, as
   `mac/src/BuildSignature.swift` reads its own);
4. it has none of the entitlements that let code into it:
   `com.apple.security.get-task-allow`,
   `com.apple.security.cs.disable-library-validation`,
   `com.apple.security.cs.allow-dyld-environment-variables`.

Not a hash of one build: an entry names the program across its updates, as
the keychain's access list does (`keys-on-a-mac.md` section 5, point 2).
An ad-hoc build cannot be an entry
([`admit-generally-only-identified-code.md`](admit-generally-only-identified-code.md)
admits one by hash for a shared key's question; the holder's keys that do not
ask are worth more than one question).

### The list

- **The built-in entry**: the holder's own team (its `TEAM_ID`, already
  built in) and pledge's identifier, built in when the identifiers are
  fixed in L8. A holder built without pledge's identifier refuses every
  caller.
- **The stored entries** (Q2 a: with the GUI, not in L8): one item of the
  login keychain, service `pledge-key-holder.callers`, account `own`, with
  an access list that names the holder, holding the entries and a tag:
  HMAC-SHA-256 with the holder's own secret over a word for the kind and the
  entries, as for a key's items
  ([`mac-holder-tags-its-own-keys.md`](mac-holder-tags-its-own-keys.md)). It
  is read at every accept. An item without a good tag counts as no stored
  entries: deleting or replacing it only narrows the list to the built-in
  entry. Entries of the holder's own team only.
- **A change** is two operations of the holder that asks, `allow` and
  `disallow` (team, identifier, words, timeout), in a protocol version 2. Each
  is accepted only on a connection that passed, raises the system's
  authentication with fixed words that name the team and the identifier and
  say that this program will reach pledge's keys without pledge, and writes
  the item only after `done`, as `check` does
  ([`presence-for-acts-without-a-signature.md`](presence-for-acts-without-a-signature.md):
  enforced by the holder's code, not by a key). `disallow` asks too, as the
  operator decided for every change. The built-in entry cannot be removed.
- **pledge** lists the stored entries at its start and shows an entry it has
  no record of adding, as it shows a key that is `not-own`.

### The test tool

`pledge-key-holder-drive` does what pledge does: listening socket, connect,
the holder with that socket as standard input. To be answered it must pass
like pledge: signed with the team, hardened runtime, an identifier of its
own. `make program` takes a second identifier (`TRY_ID`) that becomes a
second built-in entry, for hand checks only; the package of L8 builds the
holder without it. The fake (`mac/src/fake/`) stands in for the token check
as it stands in for the keychain: a test says whether the peer passes.

## Consequences

### Where it enters the Mac package for persons (L8)

A point of L8 beside the fixed holder and dialog (the package's holder and
dialog are built in, `config.json` cannot turn them off): when the
identifiers are fixed, pledge's identifier goes into the holder, the
transport of both sides changes, and pledge is signed with the hardened
runtime and without the four entitlements, because from then on that is
what the holder checks. Until L8 the holder answers any caller, as today.

### What the pages say then (written when the operator has decided)

- **`holder-protocol.md` section 2**: pledge hands the holder a listening
  socket that no path leads to; requests and replies cross the one accepted
  connection; the holder serves only a caller that passes, and closes any
  other without a byte. "No socket" in L1 becomes "no socket another
  process can reach". Sections 3 to 9 stay version 1; `allow` and
  `disallow` are version 2, with the GUI.
- **`holder-for-a-mac.md`**: the build takes pledge's identifier and
  `TRY_ID`; the table of files gains the check of a caller (judged in
  `mac/src/`, read in `mac/src/real/`, stood in for in `mac/src/fake/`). The
  first signed run gains, before step 9: the unsigned tool is refused
  (`the caller is not allowed: ...`, status 2 at the tool, no dialog); the
  tool signed under `TRY_ID` with the hardened runtime is answered; a holder
  built without `TRY_ID` refuses the signed tool; the unsigned tool connects
  and then `exec`s the signed one, and is refused (**to see**: this is the
  step that shows the audit token holds against `exec`). Steps 9 to 44 use
  the signed tool.
- **`keys-on-a-mac.md` section 3.3**: "only pledge can read the handle"
  becomes "only the key holder can read the handle, and it answers only
  pledge (or a program the person allowed with a presence check)".
- **The attack table** gains a row: another program starts the key holder,
  or connects to one, and asks the keys that do not ask. Against it: the
  caller's audit token, checked against the list; a parent check would not
  hold (the `exec` above). Left: a program on the list gets what pledge gets;
  a fault in pledge itself (row 4); and, with the stored list, a secret
  planted before the first key (row 15): whoever knows the secret can tag a
  list with itself on it. pledge's showing of entries it never added makes
  that seen, not prevented. Row 15's "what is left" names the list.

### What waits on it

The delegation that narrows parameters
([`city-mail-as-a-procession-service.md`](../../../doc/adr/city-mail-as-a-procession-service.md),
Q6 b) is a check in pledge before the key for automatic approvals signs.
While any program of the account can have that key sign without pledge, the
narrowing narrows nothing for such a program; that draft's table marks both
as "before any automatic send". The same holds for the ceilings. What this
draft does not close: the ceilings and the narrowings are in
`delegations.json`, pledge's own store in the person's directory
(`SPEC.md` section 4, "Like the ceilings, this is pledge's own store and
check: no key enforces it"); a program that writes that file widens what
pledge itself lets through.

### Not verified

Nothing here was run; every statement about macOS is read from Apple's
documentation and headers and XNU's sources as the designer remembers them,
not checked on a Mac:

- that `LOCAL_PEERTOKEN` gives the token of the connecting process, taken at
  `connect`, also when the listening socket was inherited by another process;
- that the process version in a token changes at `exec`, so that
  `SecCodeCopyGuestWithAttributes` with a token taken before an `exec` finds
  no code;
- that the dynamic status gives the hardened runtime, ad-hoc and debugged
  flags of another process of the same uid, and that the entitlements read
  through the token are those of the running code, not of its file now;
- that `SIGSTOP` and `SIGCONT` to the holder are allowed to a program of the
  same account under the hardened runtime (the `exec` above rests on it; the
  conclusion does not, since the race can also be won without it);
- that none of this needs an entitlement or shows a dialog.

The hand steps above are where these show; they are the operator's.
