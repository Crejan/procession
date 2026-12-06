---
id: mac-holder-answers-only-an-allowed-caller
title: On a Mac the key holder answers only pledge, identified by the audit token of the process that connects, with no list that grows
date: 2026-12-03
status: superseded
superseded-by: mac-holder-binds-each-request-to-pledge
---

# On a Mac the key holder answers only pledge, identified by the audit token of the process that connects, with no list that grows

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

The operator first decided on 2026-12-03 (recorded in
[`../../../doc/adr/city-mail-as-a-procession-service.md`](../../../doc/adr/city-mail-as-a-procession-service.md),
"The key holder's parent process"): the holder accepts only a parent on an
allowlist of code signatures, by default pledge alone, later extensible in
pledge's Mac GUI. The first form of this draft worked out the details and
asked two questions (Q1 and Q2 below). The operator's answer to them, the
same day, replaces the allowlist (section "Decided").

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
- The peer of a Unix domain socket is attested less than this draft read
  (corrected, see "Corrections"). `getsockopt(LOCAL_PEERTOKEN)` takes, at the
  moment of the call, the process id that last bound, listened, accepted,
  connected, sent, received or polled on the peer's socket, and gives the
  audit token of whatever runs under that id now; no token is taken at
  `connect` (XNU, tag `xnu-12377.1.9`: `bsd/kern/uipc_usrreq.c` lines
  900-935, `bsd/kern/uipc_socket.c` lines 400-423). An audit token carries a
  process version besides the process id, and every `exec` changes the
  version and keeps the id (`bsd/kern/kern_exec.c` lines 7096-7105).
  `SecCodeCopyGuestWithAttributes` with `kSecGuestAttributeAudit` takes such a
  token, and `SecCodeCheckValidity` checks the running code against a
  requirement. But the token `LOCAL_PEERTOKEN` gives is made at the call: a
  connection made by C before its `exec` of the signed pledge is named as
  pledge, with a valid token.
- `SPEC.md` section 11 lists "who a program is, from its code signature" as
  open for `control.sock` as well; nothing in the project checks a peer's
  signature yet. The holder's check of its own signature
  (`mac/src/real/OwnSignature.swift`) is the only signature check that is
  built, and it is the model for this one.

### The options

#### Q1. What the holder identifies

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| **a. The process that connects**, over a listening socket pledge hands the holder as its standard input (below) | the transport of `holder-protocol.md` section 2 changes; pledge's side is a Unix socket in Rust's standard library; the test tool does what pledge does | a program that connects as itself (corrected: the identity is looked up by process id when the holder asks, not taken at connect) | a program that connects and then `exec`s the signed pledge in the same process (see "Corrections"); a fault in pledge itself (it gets every key) |
| b. The same check over XPC, with a peer code signing requirement set on the connection | the holder becomes an XPC service started by `launchd`, the protocol's framing moves into XPC messages, pledge calls `libxpc` from Rust; the most change | the same, through Apple's own interface for exactly this check | as a, plus `launchd`'s lifecycle in place of pledge's |
| c. **The parent**, by process id, checked at the start and again until the end | the least: one check in the holder | a program that starts the holder and stays itself | the `exec` above: any program of the account still gets the keys that do not ask. Section 3.3 stays untrue; a row in the attack table must say so |

A standard input that is one end of a `socketpair` (cheaper than a: no path)
was not chosen: whose token the kernel reports for a socket pair, and when
it is taken, is not documented that the designer found.

The designer recommended a.

#### Q2. When the list can grow, and by whom

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. The Mac package builds the built-in entry only (pledge); a stored list and two operations to change it come with the Mac GUI, entries of the holder's own team only | nothing until the GUI | until the GUI no program can be added, so nothing can add itself | the GUI's need waits for the GUI |
| b. The Mac package builds the stored list too, own team only | two operations, a keychain item, hand checks, all before anyone uses them | the same as a, earlier | a secret planted before the first key tags a list with the planter on it (attack 15 of `keys-on-a-mac.md`) |
| c. As a, but entries of any team | as a | as a | a program of any developer that the person admits gets every key that does not ask, without pledge's ceilings |

The designer recommended a. The operator chose none of the three: no list
grows, ever (below).

## Decision

### Decided

The operator decided on 2026-12-03, on the first form of this draft (procession `7752f7b`), verbatim:

> Q1: a, the holder checks the connecting process by its audit token, not
> the parent by pid.
> Q2: only pledge, for good. This changes my earlier word (later extensible
> in the Mac GUI): there is no stored list and no extension in a GUI; the
> holder answers only its built-in entry, the team of the holder and the
> identifier of pledge. Another program that needs a key goes through the
> sockets of pledge, where its dialogs, ceilings and presence checks hold.
> The hand test the draft names (the unsigned tool connects, becomes the
> signed one by exec, and is refused) is the evidence before this is
> trusted.

So:

- The holder identifies **the process that connects** to it, by the audit
  token the kernel gives for the connection, never its parent.
- It answers **only pledge**: one entry, built into the holder, the
  holder's own team and pledge's identifier. There is no stored list, no
  operation that adds or removes an entry, no protocol version for one, and
  no extension in a GUI.
- **Another program that needs a key goes through pledge's sockets**
  (`agent.sock`, `service.sock`, `control.sock`; `../SPEC.md` sections 3, 4
  and 7), where pledge's dialogs, ceilings and presence checks hold.
- **The hand test below** (section "The hand test") is the evidence before
  this is trusted. Until the operator has run it on a signed build and
  recorded it, the check is built, not shown.

What follows is the designer's form of that decision. It adds no choice the
operator has to make; where it is stricter than the first form, it says so.

### The channel

```mermaid
sequenceDiagram
    participant P as pledge serve
    participant H as key holder
    participant X as another program of the account
    P->>P: listening socket in a fresh directory, mode 0700
    P->>P: connect to it; the listener is pledge itself
    P->>P: remove the path and the directory
    P->>H: start, the listening socket as standard input
    H->>H: accept one connection, read its audit token
    H->>H: same uid, team and pledge's identifier, hardened runtime, valid, not debugged
    H-->>P: protocol version 1 on this connection
    X->>H: a connection of its own (a holder X started, or the window before the path is gone)
    H-->>X: closed, nothing written; the reason on standard error; the holder ends
```

- **pledge** makes a listening Unix socket in a directory it creates for it
  (mode 0700), connects to it, checks that the listener is its own process
  (the peer's process id: `LOCAL_PEERPID` on a Mac, `SO_PEERCRED` on
  Linux), removes the path and the directory, starts the holder with the
  listening socket as standard input, and closes its own copy of the
  listening socket. After that no path leads to the socket. The holder's
  standard output is not used.
- **The holder** accepts **one** connection on its standard input, reads the
  peer's audit token and checks it (below). A connection that passes is
  served by protocol version 1 as it stands, sections 3 to 9 unchanged, and
  the holder accepts no other. A connection that does not pass is closed
  without a byte, the reason goes to standard error, and the holder ends
  with status 2. The holder touches the keychain only after a connection
  has passed. A standard input that is no listening socket ends the holder
  with status 2, before the keychain.

  Stricter than the first form, which went on accepting until one
  connection passed: a holder that ends at the first refusal leaves no
  process waiting on a socket nobody can reach, and the hand test ends by
  itself. What it costs: a program of the account that connects first, in
  the window before pledge removes the path, makes pledge's start fail. That
  program can end pledge anyway; it gains no signature.
- **pledge's end** sees a refusal as an end of file before the version
  reply: the holder does not start, and `../SPEC.md` section 8 already stops
  the start then.
- **The holder in files** (`pledge key-holder`) takes the same transport, so
  that pledge has one way to start a holder and the guest's tests run it.
  It checks no caller: its keys are files any program of the account can
  read (`../SPEC.md` section 8, "That form protects nothing and says so when
  it starts").

### What identifies pledge

A caller passes when all hold, each read from the running process through
its audit token:

1. its effective and real uid are the holder's own;
2. its code satisfies `anchor apple generic and certificate
   leaf[field.1.2.840.113635.100.6.1.13] exists and certificate
   leaf[subject.OU] = "<team>" and identifier "<identifier>"` with the
   holder's built-in team and pledge's built-in identifier (a Developer ID
   Application certificate of that team, that identifier):
   `SecCodeCheckValidity` on the code the token names;
3. the system holds the running code valid, it runs with the hardened
   runtime, it is not ad-hoc signed and not debugged (the dynamic status, as
   `mac/src/BuildSignature.swift` reads its own);
4. it has none of the entitlements that let code into it:
   `com.apple.security.get-task-allow`,
   `com.apple.security.cs.disable-library-validation`,
   `com.apple.security.cs.allow-dyld-environment-variables`.

Not a hash of one build: the entry names pledge across its updates, as the
keychain's access list does (`keys-on-a-mac.md` section 5, point 2). An
ad-hoc build is never answered.

### What is built in

- **The team** is the holder's `TEAM_ID`, already built in.
- **pledge's identifier** is a second value of the build, `CALLER_ID`.
  `make program` refuses without it: there is no build of the real holder
  that answers any caller.
- **The package for persons** builds the holder with pledge's release
  identifier, fixed with the package's identifiers.
- **A hand check** builds the holder with an identifier of its own and signs
  the test tool under it, so that to that holder the tool is pledge. No
  second entry exists for it. Such a holder's items are given only to a
  holder of the same team and identifier (`holder-for-a-mac.md`, "The first
  signed run"), so it never reaches a person's keys.

### The test tool

`pledge-key-holder-drive` does what pledge does: listening socket, connect,
the holder with that socket as standard input. To be answered it must pass
like pledge: signed by the team under the holder's `CALLER_ID`, with the
hardened runtime and without entitlements. For the hand test it has one
mode more, `--exec-after-connect <program>`: it makes the listening socket,
connects to it, removes the path and then, **before any holder runs**,
becomes the named program by `exec`, keeping the listening socket and the
connection open. The named program starts the holder with that listening
socket and speaks over the inherited connection. So the holder accepts a
connection that a process made before its `exec`, while the process that
now holds it, and the holder's parent, is the signed tool: the attack of
"What a parent's signature is worth", with the check made after the `exec`,
never before. The fake (`mac/src/fake/`) stands in for the
token check as it stands in for the keychain: a test says whether the peer
passes.

### The hand test

The operator's, on their own Mac, in a terminal of the logged-in session
(not over `ssh`), on the commit that lands the build; it belongs to the
first signed run of [`../doc/holder-for-a-mac.md`](../doc/holder-for-a-mac.md)
and goes there, before its step 9, when the build lands. The commands below
are the form the build must make true; the build's page is checked against
them. Record date, `git rev-parse HEAD`, `sw_vers` and what each step
showed.

From the root of the checkout, in zsh. The four values are set once; the
three `...` are the operator's, as in the first signed run:

```sh
cd crates/p-ledge/mac
make clean && make drive
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name in: security find-identity -v -p codesigning
CALLER_ID=...   # an identifier for this run only, for example de.example.pledge-try
H=$PWD/build/pledge-key-holder
D=$PWD/build/pledge-key-holder-drive
cp $D $PWD/build/pledge-key-holder-drive-signed
S=$PWD/build/pledge-key-holder-drive-signed
```

| | Command | What to see |
|---|---|---|
| 1 | `make program TEAM_ID=$TEAM` | `make` stops: `CALLER_ID is required`; nothing built |
| 2 | `make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID` | one `swiftc` line, the three warnings of the first signed run, no error |
| 3 | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.holder --sign $IDENTITY $H` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| 4 | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as 3 |
| 5 | `$D $H list` | the unsigned tool: `pledge-key-holder: the caller is not allowed:` and the reason (not signed), then `the holder closed the connection before the version reply` and `the holder ended (status 2)`; no prompt, no dialog |
| 6 | `$S $H list` | the signed tool: `version 1, asks: true`; no dialog. **Stop** if 5 or 6 shows otherwise |
| 7 | `$D --exec-after-connect $S $H list` | **the test**: the unsigned tool connects, becomes the signed one by `exec`, the signed one starts the holder, and the holder refuses: `the caller is not allowed:` and the reason (write it down as it comes; by XNU's source this step shows `version 1`, see "Corrections"), then `the holder closed the connection before the version reply`, status 2; no prompt, no dialog. **Stop** and write down every line if it says `version 1`: the audit token does not hold against `exec`, and the check is not trusted |
| 8 | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S`, then `$S $H list` | the keychain's prompt as 3; then refused as 5: the right team under another identifier is not pledge |
| 9 | `codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S`, then `$S $H list` | as 8: the right identifier without the hardened runtime is refused |
| 10 | `pgrep -fl pledge-key-holder` | nothing: no holder is left |
| 11 | `make clean` | `build/`, with the signed programs, is gone |

Steps 5 to 9 make no key and need none: the holder refuses before the
keychain. The tool's own words above (`the holder closed the connection
before the version reply`) are fixed by the build; the holder's words after
`the caller is not allowed:` name the check that failed and are written
down as they come.

## Consequences

### Where it enters the Mac package for persons (L8)

A point of the Mac package beside the fixed holder and dialog (the package's
holder and dialog are built in, `config.json` cannot turn them off): when
the identifiers are fixed, pledge's identifier goes into the holder as
`CALLER_ID`, and pledge is signed with the hardened runtime and without the
three entitlements, because from then on that is what the holder checks. The
check itself and the transport are built before the package, in
`crates/p-ledge`; until they land the holder answers any caller, as today.

### What the pages say when it is built

- **`holder-protocol.md` section 2**: pledge hands the holder a listening
  socket that no path leads to; requests and replies cross the one accepted
  connection; a Mac holder serves only pledge and closes any other
  connection without a byte. "No socket" in L1 becomes "no socket another
  process can reach". Sections 3 to 9 stay version 1.
- **`holder-for-a-mac.md`**: the build takes `CALLER_ID`; the table of files
  gains the check of a caller (judged in `mac/src/`, read in
  `mac/src/real/`, stood in for in `mac/src/fake/`); the first signed run
  gains the hand test above before its step 9, and its later steps use the
  signed tool.
- **`keys-on-a-mac.md` section 3.3**: "only pledge can read the handle"
  becomes "only the key holder can read the handle, and it answers only
  pledge". The attack table's row for another program that starts the key
  holder (written now, with what is left today) then names the audit token
  as what stands against it.
- **`../SPEC.md` section 8**: the check is built.

### What waits on it

The delegation that narrows parameters
([`city-mail-as-a-procession-service.md`](../../../doc/adr/city-mail-as-a-procession-service.md),
Q6 b) is a check in pledge before the key for automatic approvals signs.
While any program of the account can have that key sign without pledge, the
narrowing narrows nothing for such a program; that draft's table marks both
as "before any automatic send". The same holds for the ceilings. The path
through pledge, a program that writes `delegations.json`, is closed by the
accepted
[`a-delegations-grant-is-fixed-in-its-certificate`](../../../doc/adr/a-delegations-grant-is-fixed-in-its-certificate.md),
not here.

What this decision leaves open, on purpose: a fault in pledge itself gets
every key (attack 4 of `keys-on-a-mac.md`); the developer identity signs
whatever is pledge (attack 6); and no program but pledge can use a key
directly, so a program such as p-reserve reaches its bound key only through
pledge's sockets (`../SPEC.md` section 9 already has it so).

### Not verified

Nothing here was run; every statement about macOS is read from Apple's
documentation and headers and XNU's sources as the designer remembers them,
not checked on a Mac:

- that `LOCAL_PEERTOKEN` gives the token of the connecting process, taken at
  `connect`: read after acceptance in XNU's source, it is not so (see
  "Corrections");
- that the process version in a token changes at `exec`, so that
  `SecCodeCopyGuestWithAttributes` with a token taken before an `exec` finds
  no code: XNU's source has it so (see "Corrections"), but `LOCAL_PEERTOKEN`
  takes no token before the `exec`;
- that the dynamic status gives the hardened runtime, ad-hoc and debugged
  flags of another process of the same uid, and that the entitlements read
  through the token are those of the running code, not of its file now;
- that `SIGSTOP` and `SIGCONT` to the holder are allowed to a program of the
  same account under the hardened runtime (the `exec` above rests on it; the
  conclusion does not, since the race can also be won without it);
- that none of this needs an entitlement or shows a dialog.

## Corrections

- 2026-12-03: the builder of the check read Apple's published XNU, tag
  `xnu-12377.1.9` (commit `f6217f891ac0bb64f3d375211650a4c1ff8ca1ea`), and
  the designer read the same places: `getsockopt(LOCAL_PEERTOKEN)` takes no
  token at `connect`. It takes the process id that last bound, listened,
  accepted, connected, sent, received or polled on the peer's socket
  (`bsd/kern/uipc_socket.c` lines 400-423 and the callers of
  `so_update_last_owner_locked`), and at the moment of the call gives the
  audit token of whatever runs under that id now (`bsd/kern/uipc_usrreq.c`
  lines 900-935). An `exec` keeps the id and changes the process version
  (`bsd/kern/kern_exec.c` lines 7096-7105). So a process that connects and
  then `exec`s the signed pledge, while another process keeps a copy of the
  connection, is named as pledge. Under "What a parent's signature is worth",
  the statement that the token is that of the process that connected and
  that a connection made before an `exec` names no running code became what
  the source says; in the table of Q1, option a's "taken at connect" became
  the lookup by process id; in the hand test, step 7's expectation now says
  that by the source it shows `version 1`, its Stop case; under "Not
  verified", the first two points say what the source showed. Not run on a
  Mac; the XNU of the running macOS was not checked against the tag. pledge's
  own check of its listener by `LOCAL_PEERPID` is supported by the same
  source (`bsd/kern/uipc_socket2.c` line 384). The decision is unchanged; the
  question what binds the holder to pledge instead is the draft
  [`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md).
- 2026-12-03: under "Where it enters the Mac package", "without the four
  entitlements" became "without the three entitlements". "What identifies
  pledge", point 4, has named three since the first draft; there is no
  fourth. The decision is unchanged.
