---
id: mac-holder-binds-each-request-to-pledge
title: On a Mac the key holder is a launchd service reached over XPC, and XPC delivers only what a sender satisfying pledge's code signing requirement sent; pledge checks the holder's the same way
date: 2026-12-03
status: proposed
supersedes: mac-holder-answers-only-an-allowed-caller
---

# On a Mac the key holder is a launchd service reached over XPC, and XPC delivers only what a sender satisfying pledge's code signing requirement sent; pledge checks the holder's the same way

## Context

The accepted
[`mac-holder-answers-only-an-allowed-caller`](mac-holder-answers-only-an-allowed-caller.md)
decides that the key holder answers only pledge, with no list that grows,
and that it identifies the process that connects by the audit token of a
Unix socket's peer. Its "Corrections" record what Apple's published XNU (tag
`xnu-12377.1.9`) says against that: `getsockopt(LOCAL_PEERTOKEN)` gives the
token, at the moment of the call, of whatever runs under the process id that
last used the peer's socket, and an `exec` keeps the id. So a program of the
account that has a child connect and then `exec` the signed pledge, while it
keeps a copy of the connection, is expected to be answered as pledge. That
is the exec finding. Over a Unix socket the source offers no identity of the
sender taken when it sent. What the kernel does take when a message is sent
is the audit trailer of a Mach message: the sender's token, with its process
version, on each message. XPC's check of a peer's code signing requirement
rests on that.

The first form of this draft (procession `b545df9`) asked the operator to
choose between a (keep the socket check and name the gap), b (requests as
Mach messages of our own, the token from each message's trailer) and c (XPC
with a code signing requirement on the peer, the holder a `launchd`
service). The designer recommended b, with c as the fallback.

### Decided

The operator decided on 2026-12-03, 19:09 UTC, verbatim:

> c: XPC with a code signing requirement on the peer, the check Apple
> provides for this, rather than a Mach transport of our own. The holder
> becomes a launchd service. My decision stays: only pledge, no list. Write
> the draft and the hand steps for that; step 7 of the hand test is
> rewritten for it.

This draft works c out. It supersedes the accepted ADR as a whole, because
that ADR's channel (a listening socket pledge hands its child) is what c
replaces; everything of it that c keeps is stated again below, so that once
this draft is accepted the earlier one need not be read. What it leaves to
the operator is one question, Q1.

### What XPC gives, as read

Read from Apple's documentation and headers as the designer knows them, not
run (see "Not verified"); the spike below is what shows it:

- A `launchd` job of the person's GUI session can name Mach services in its
  property list (`MachServices`). `launchd` registers each name in that
  session's bootstrap namespace, starts the job when the first message for
  it arrives, and hands the listening port to the program, which takes it
  with `xpc_connection_create_mach_service(name, queue,
  XPC_CONNECTION_MACH_SERVICE_LISTENER)`. Any process of that session can
  look the name up and connect.
- `xpc_connection_set_peer_code_signing_requirement` (macOS 12 and later)
  sets a code signing requirement, in the requirement language of
  `codesign`, on a connection. libxpc then delivers a message only if its
  sender satisfies the requirement; one that does not is dropped and the
  connection gets the error `XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT`. The
  sender is taken from the audit token the kernel put on that message when it
  was sent, so a message sent by a process before it became pledge by `exec`
  names the old process version and no running code. That XPC takes the
  sender from the token the message was sent with, and not from the process
  id when the message is delivered, is the property everything here rests
  on; the spike's step 5 shows it. Whether libxpc checks every message or only
  a connection's first, step 5 does not show: both things the unsigned sender
  sends (the connection's set-up and its request) leave before the `exec`.
  The design does not need it, as the next point says.
- **Why a check of the first message is enough.** A later message on a
  connection comes only from a task that holds a send right to the holder's
  end of it. As read from XNU, not run: a child made by `fork` gets none of
  its parent's port rights but the special ports, and a right reaches another
  task only in a message that a holder of the right sends. pledge starts
  other programs only as its children (`std::process::Command`), never
  replaces itself by `exec`, and hands no right on; code that runs inside
  pledge is attack 4 of [`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md)
  and, without the hardened runtime, Q1. So a connection whose first message
  came from pledge carries only pledge's messages, and one whose first
  message did not is cancelled by the holder. This holds as long as pledge
  never replaces itself by `exec` while it holds a connection to the holder.
  Telling the two checks apart on a Mac would need a second sender on one
  connection, which libxpc's public interface does not offer; the spike has
  no step for it.
- The same call on the client side makes pledge talk only to a service whose
  signature satisfies pledge's requirement.

## Decision

### What stays of the accepted ADR

- **Only pledge, for good.** The holder answers one entry, built into the
  holder: the holder's own team and pledge's identifier (`CALLER_ID`). There
  is no stored list, no operation that adds or removes an entry, no protocol
  version for one, and no extension in a GUI.
- **Another program that needs a key goes through pledge's sockets**
  (`agent.sock`, `service.sock`, `control.sock`; [`../SPEC.md`](../SPEC.md)
  sections 3, 4 and 7), where pledge's dialogs, ceilings and presence checks
  hold.
- **`make program` refuses without `CALLER_ID`**: no build of the real
  holder answers any caller. The package for persons builds the holder with
  pledge's release identifier; a hand check builds it with an identifier of
  its own and signs the test tool under it, so that to that holder the tool
  is pledge. Such a holder's items are given only to a holder of the same
  team and identifier, so it never reaches a person's keys.
- **The hand test is the evidence before the check is trusted.** Until the
  operator has run it on a signed build and recorded it, the check is built,
  not shown.

### What identifies pledge

The holder sets this requirement on every connection it accepts, before the
connection's first message is delivered, with its built-in team and
`CALLER_ID`:

```text
anchor apple generic
and certificate leaf[field.1.2.840.113635.100.6.1.13] exists
and certificate leaf[subject.OU] = "<team>"
and identifier "<CALLER_ID>"
and !(entitlement["com.apple.security.get-task-allow"] exists)
and !(entitlement["com.apple.security.cs.disable-library-validation"] exists)
and !(entitlement["com.apple.security.cs.allow-dyld-environment-variables"] exists)
```

That is points 2 and 4 of the accepted ADR's "What identifies pledge": a
Developer ID Application certificate of the holder's team, pledge's
identifier, none of the three entitlements that let code in. Point 3 in
part: a requirement is checked against the running code, so code that is no
longer valid fails, and an ad-hoc signature has no anchor and fails. Point 1,
the holder's own uid, is no part of the requirement language: the holder
refuses a connection whose `xpc_connection_get_euid` is not its own, as a
second check beside XPC's. A uid does not change by `exec` of a program
that is not set-uid, so this check does not need the message's token.

What the requirement language has no term for, as the designer knows it, is
the hardened runtime. Whether pledge runs with it is Q1.

### Q1. pledge's hardened runtime

Without the hardened runtime, `DYLD_INSERT_LIBRARIES` and libraries of
another team load into pledge: a program of the account that starts such a
pledge runs its own code inside a process that satisfies the requirement.
That needs a pledge signed by the team, under pledge's identifier, without
the hardened runtime. The release signs pledge with it (notarization needs
it), and a hand check signs its tool under an identifier of its own run, so
such a pledge exists only if the team's identity signs one (attack 6 of
[`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md): the identity signs
whatever is pledge).

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **The requirement as above; the hardened runtime is a property of how pledge is signed**: the package's signing step refuses a pledge without it, and the holder's page says that the holder does not check it | one check in the package's signing step | every program of the account but a pledge the team signed without the hardened runtime | a pledge under the release identifier, signed by the team without the hardened runtime, lets code into it. Step 9 of the hand test shows the tool without it answered, as the known limit |
| b. As a, and the holder reads the message's audit token itself (`xpc_dictionary_get_audit_token`, not a public interface) and checks the dynamic status as the socket build does | the check built now in `mac/src/real/CallerSignature.swift` stays, fed from the message; a private interface that a macOS update may change or take away | as a, and also such a pledge | the use of a private interface: if it goes, the holder must refuse every caller until it is replaced |
| c. As a, and the holder takes a lightweight code requirement in place of the string, if one can require the hardened runtime | not known whether one can; the spike would have to show it first | as b, through a public interface | unknown until the spike; if none can, a or b |

**Recommendation: a.** The hardened runtime of pledge is a signing act of
the same identity the requirement trusts anyway; b buys a check against
that identity's own mistake with a private interface, and c is not known to
exist.

### The holder as a launchd service

- **Two launch agents per person**, as
  [`mac-process-split`](mac-process-split.md) has two holders: the labels and
  Mach service names `<holder identifier>.asking` and
  `<holder identifier>.automatic`, where the holder identifier is the code
  signing identifier the holder is signed under. Both run the same program,
  in the person's GUI session (`LimitLoadToSessionType` `Aqua`), started by
  `launchd` when pledge first sends to them.
- **The program takes one argument**, `asking` or `automatic`, and registers
  the Mach service named by its own signing identifier, a dot and that word.
  It reads its own signature first, as it does today, and any other argument,
  none, or a build it refuses ends it with status 2 before it registers
  anything or touches the keychain. It reads no setting and no environment
  variable.
- **Installed by the package for persons**: the program at a root-owned path
  as today, and the two property lists in `/Library/LaunchAgents/`, owned by
  root and not writable by the person. `launchd` loads them into the GUI
  session of every person who logs in; each person gets their own two
  processes, with their own login keychain, and only when their pledge
  sends to them. The package's install step bootstraps them into the
  session of a person logged in at the time
  (`launchctl bootstrap gui/<uid> <plist>`); otherwise they load at the next
  login. Taking the package away boots them out and removes them.
- **For a hand check** the property list is made in `mac/build/` by the
  Makefile, with the build's absolute path, standard error to a file in
  `mac/build/`, and `ThrottleInterval` 1 (so that a holder that ended
  quickly is started again at once); it is bootstrapped by hand and booted
  out at the end. Nothing is written outside `mac/build/` but the keychain
  items the run makes and removes.
- **The holder serves each connection that passes** and holds one call
  pending at a time in the process, as today. While a sign, check or retire
  is pending, a message other than stop on that call's connection, or any
  request on another connection, cancels the connection it came on. What
  ended the holder before (a broken frame, a message of another form) now
  cancels that connection. When the last connection it served ends, the
  holder ends with status 0; `launchd` starts it again at the next message.
- **A refusal** reaches the holder as `XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT`
  on that connection: the message is never delivered, the holder cancels the
  connection and writes `the caller is not allowed: it does not satisfy
  pledge's requirement`. It does not end, so a refused program cannot end
  pledge's connection or make pledge's start fail (the socket build's "a
  program that connects first makes pledge's start fail" is gone). XPC
  gives no finer reason than that.
- **Its lines of diagnosis** go to standard error and to the unified log
  (subsystem: the holder identifier; the words public, never a key, a handle
  or a signature). It writes one line when a connection's first message
  passed, `serving a caller that passed as pledge`, so that a hand check can
  see a pass as well as a refusal.

### pledge's side

- **`config.json` gains `key_holder_service`** (Mac only): the holder
  identifier. With it, `pledge serve` uses the two services; with
  `key_holder` as well, or on Linux, the start stops. `key_holder` keeps its
  meaning (a program pledge starts as its child over the socket, for the
  holder in files' kind and for the fake). `dialog` needs one of the two.
  What `../SPEC.md` section 8 says of `key_holder` holds of it: what is named
  and cannot be used stops the start, and pledge never falls back to keys in
  files.
- **pledge checks the holder.** At its start pledge reads its own team from
  its own signature; a pledge without a team stops the start with
  `key_holder_service needs a pledge signed by a team`. On each of its two
  connections it sets the requirement `anchor apple generic and certificate
  leaf[field.1.2.840.113635.100.6.1.13] exists and certificate
  leaf[subject.OU] = "<its own team>" and identifier "<holder identifier>"`.
  So a service of the same name that another program of the account put
  there (it can boot the agent out of its own session and bootstrap one of
  its own) is never taken for the holder, and its messages never reach
  pledge. XPC checks what a side receives, so pledge's first message, the
  version request, does reach such a service; it carries nothing but the
  version, and its reply is dropped, so the start stops there.
- **The start of a holder becomes a connection.** pledge connects to
  `<holder identifier>.asking` and `.automatic`, sends version 1 and takes
  the reply as today, with 10 seconds for `launchd` to start the program. It
  starts no process.
- **A Mac without the service** (not installed, or pledge not in a GUI
  session, for example over `ssh`): the connection fails with
  `XPC_ERROR_CONNECTION_INVALID`; pledge names the service and says `the key
  holder service is not there: it comes with the package, and is reached
  only from a session logged in at the Mac`, and does not start.
- **The holder ends** while pledge runs (`XPC_ERROR_CONNECTION_INTERRUPTED`):
  as [`../doc/holder-protocol.md`](../doc/holder-protocol.md) section 7 has
  it for a holder that dies: the pending call fails, pledge does not use that
  holder again, and every later call fails until `pledge serve` is started
  again. pledge does not reconnect, even though `launchd` would start the
  program again.

### The transport

- **The bytes of version 1 stay**: sections 3 to 9 of
  [`../doc/holder-protocol.md`](../doc/holder-protocol.md) unchanged, the
  version stays 1.
- **One frame per message.** Each XPC message is a dictionary with one key,
  `frame`, whose value is data: exactly the bytes of one frame of version 1,
  its length included, as they cross the socket today. A message of any
  other form cancels the connection. Both sides send with
  `xpc_connection_send_message`, never the reply form, so stop can follow a
  request as it does today; messages on one connection arrive in order.
- **The end of either side** is the connection's end: invalid or
  interrupted, as above.
- **The holder in files and the fake** keep the socket that pledge hands its
  child (section 2 as it stands), so that the guest's tests, and `cargo test`
  against the fake on a Mac, run without `launchd`. The fake answers any
  caller. The real holder does not take the socket: a standard input that is
  a socket is no argument it takes.

### libxpc from Rust

pledge calls libxpc through bindings of its own, in one module that builds
only for macOS: the dozen functions it needs
(`xpc_connection_create_mach_service`, `_set_event_handler`, `_resume`,
`_send_message`, `_cancel`, `_set_peer_code_signing_requirement`, the
dictionary and data calls, `xpc_get_type`, the error objects), the event
handler as a block through the crate `block2`, on a serial dispatch queue of
its own. The handler passes each frame's bytes, or the end, into a channel;
pledge's existing holder client reads frames from that channel and sends its
frames as messages, so it keeps speaking version 1 as it does over the
socket. pledge's own team is read through Security.framework
(`SecCodeCopySelf`, `SecCodeCopySigningInformation`, the team identifier).
Every `unsafe` is in that module. The guest can type-check it for an Apple
target where that target's standard library is installed; it cannot link or
run it.

### The test tool

`pledge-key-holder-drive` does what pledge does: it connects to
`<holder identifier>.asking`, sets pledge's requirement on the holder, and
speaks version 1. `make drive TEAM_ID=... HOLDER_ID=...` builds the two
values in; `make drive` refuses without them. Its form is
`pledge-key-holder-drive VERB ...` (no program: it starts none). Two forms
are new:

- `--exec-after-send TOOL VERB ...`: connects, sends the verb's first
  request, waits until libxpc has handed the message to the kernel
  (`xpc_connection_send_barrier`), and then becomes `TOOL wait 10` by `exec`,
  in the same process. It prints `sent as the unsigned tool; becoming the
  signed one by exec` before the `exec`.
- `wait SECONDS`: prints `waiting SECONDS s, sending nothing` and sleeps.

`--exec-after-connect` goes with the socket.

### The hand test

The operator's, on their own Mac, in a terminal of the logged-in session
(not over `ssh`, where the GUI session's services are not reached), on the
commit that lands the holder under c. It replaces the section "Who the
holder answers" of the first signed run in
[`../doc/holder-for-a-mac.md`](../doc/holder-for-a-mac.md) and the hand test
of the accepted ADR; the build's page is checked against it. Record the
date, `git rev-parse HEAD`, `sw_vers` and what each step showed.

From the root of the checkout, in zsh. The three `...` are the operator's,
as in the first signed run; everything else is set from them:

```sh
cd crates/p-ledge/mac
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name in: security find-identity -v -p codesigning
CALLER_ID=...   # an identifier for this run only, in reverse-DNS form, for example de.example.pledge-try
HOLDER_ID=$CALLER_ID.holder
make clean && make drive TEAM_ID=$TEAM HOLDER_ID=$HOLDER_ID && make agent HOLDER_ID=$HOLDER_ID
H=$PWD/build/pledge-key-holder
D=$PWD/build/pledge-key-holder-drive
cp $D $PWD/build/pledge-key-holder-drive-signed
S=$PWD/build/pledge-key-holder-drive-signed
AGENT=gui/$(id -u)/$HOLDER_ID.asking
LOG=$PWD/build/pledge-key-holder.log
```

This block takes the place of the one at the head of the first signed run,
and the table below the place of its steps 8a to 8h, after its step 8. The
`make` line prints one `swiftc` line and `wrote build/` with the property
list's name and `get-task-allow.plist`. The holder is built in step 1 of the first signed run
(`make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID`) and signed in its steps
3 and 5 as today, under `$HOLDER_ID`.

| | Command | What to see |
|---|---|---|
| A | `launchctl bootstrap gui/$(id -u) $PWD/build/$HOLDER_ID.asking.plist` | no output. Then `launchctl print $AGENT`: among its lines `state = not running` and `program = ` with the path of `$H` |
| B | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| C | `$D list` | the unsigned tool: `the holder closed the connection before the version reply`; no prompt, no dialog. Then `tail -n 2 $LOG`: `pledge-key-holder: the caller is not allowed: it does not satisfy pledge's requirement` |
| D | `$S list` | the signed tool: `version 1, asks: true` and nothing else; no dialog. `tail -n 1 $LOG`: `serving a caller that passed as pledge`. **Stop** if C or D shows otherwise |
| E | `launchctl kickstart $AGENT; launchctl kill SIGSTOP $AGENT; $D --exec-after-send $S list & sleep 3; launchctl kill SIGCONT $AGENT; wait; sleep 1; tail -n 3 $LOG` | **the test** (step 7 of the earlier hand test). The holder is started and stopped; the unsigned tool sends its request and becomes the signed tool by `exec`, which waits 10 seconds; only then the holder goes on and reads the request, while the process that sent it runs the signed tool. On the terminal: a job number, `sent as the unsigned tool; becoming the signed one by exec`, `waiting 10 s, sending nothing`, and the job's `done` line. In the log: `the caller is not allowed: it does not satisfy pledge's requirement`, and no `serving` line after the one of D. **Stop** and write down every line if the log says `serving a caller that passed as pledge`: XPC does not check the message by the token it was sent with, and the check is not trusted. If the log shows neither line, only `a connection ended before its first message`, the request did not survive the `exec`: write it down; the step then shows nothing either way, and the spike's step 5 is what stands |
| F | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S`, then `$S list` | the keychain's prompt as B; then as C: the right team under another identifier is not pledge |
| G | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $S`, then `$S list` | as F: pledge's identifier with `get-task-allow` is refused |
| H | `codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S`, then `$S list` | under Q1 a: `version 1, asks: true`, the known limit (a pledge signed without the hardened runtime is answered); write it down. Under Q1 b: as C |
| I | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as B. `$S`, signed so, is the tool of every later step |
| J | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID.other --sign $IDENTITY $H`, then `launchctl kill SIGTERM $AGENT; sleep 1; $S list` | the prompt as B; then the tool refuses the holder: `the key holder does not satisfy its requirement`, pledge's side of the check. Then `codesign --force --options runtime --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` (step 5 of the first signed run) and `launchctl kill SIGTERM $AGENT` |
| K | `sleep 2; pgrep -fl pledge-key-holder` | nothing: the holder ended with its last connection |

Steps C to J make no key and need none: a refused caller never reaches the
keychain. The steps of the first signed run after this section stay as they
are, with two changes: the tool is called without the holder's path (`$S
list`, not `$S $H list`), and a step that re-signs `$H` is followed by
`launchctl kill SIGTERM $AGENT` if `pgrep -fl pledge-key-holder` shows one
running. Its steps 2 and 4 (the holder unsigned, or without the hardened
runtime) show the tool's `the holder closed the connection before the
version reply` and, in `$LOG`, the holder's own words as today. Its undo
section gains, before `make clean`: `launchctl bootout $AGENT`, no output,
then `launchctl print $AGENT`, which says that the service is not found.

**Whether the run goes on after a Stop.** It does not. A Stop at D or E ends
the run there: no key is made on a build whose check of its caller failed.
The operator then runs only the undo: `launchctl bootout $AGENT`, `pgrep -fl
pledge-key-holder` (nothing), `make clean`, and sends every line of the step
to the mayor. For the socket build's step 8d, which the builder of the
socket check asked about: that step is not run at all; the socket build is
not the one the hand test is for.

### What only a Mac can show first: the spike

Before the holder and pledge are built under c, two small programs show
what everything above rests on. They are the first piece of the build
(below): `mac/spike/` with a listener and a sender in Swift, a Makefile
target `spike`, removed again by the piece that lands the holder. The
listener registers the Mach service named by its argument, sets the
requirement above (team, `SPIKE_ID`, the three entitlements) on every
connection, and writes to its standard error, in `mac/build/spike.log`, one
line per event: `passed`, `refused: requirement`, `ended before a message`.
On `prompt` it asks for user presence through LocalAuthentication; on
`keychain` it adds an item of the login keychain whose access list names it,
reads it back and deletes it. The sender does what the test tool does,
including `--exec-after-send` and `wait`, and requires the listener's
signature.

The operator's, on their own Mac, in a terminal of the logged-in session,
on the commit that lands the spike. Record date, `git rev-parse HEAD`,
`sw_vers` and every step's lines. From the root of the checkout, in zsh:

```sh
cd crates/p-ledge/mac
TEAM=...        # as in the first signed run
IDENTITY=...    # as in the first signed run
SPIKE_ID=...    # an identifier for this spike only, for example de.example.xpc-spike
make clean && make spike TEAM_ID=$TEAM SPIKE_ID=$SPIKE_ID
L=$PWD/build/xpc-spike-listen
C=$PWD/build/xpc-spike-send
cp $C $PWD/build/xpc-spike-send-signed
CS=$PWD/build/xpc-spike-send-signed
SPIKE=gui/$(id -u)/$SPIKE_ID.listener
SLOG=$PWD/build/spike.log
```

The `make` line prints two `swiftc` lines and `wrote build/` with the
property list's name and `get-task-allow.plist`.

| | Command | What to see |
|---|---|---|
| 1 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID.listener --sign $IDENTITY $L`, then `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CS` | twice the keychain's password prompt for `codesign`: **Allow**, never Always Allow; then `replacing existing signature` each time |
| 2 | `launchctl bootstrap gui/$(id -u) $PWD/build/$SPIKE_ID.listener.plist`, then `launchctl print $SPIKE` | no output from the first; then among the lines `state = not running` and `program = ` with the path of `$L` |
| 3 | `$CS hello` | `answered: hello`. `tail -n 1 $SLOG`: `passed` |
| 4 | `$C hello` | `the listener closed the connection`. `tail -n 1 $SLOG`: `refused: requirement` |
| 5 | `launchctl kickstart $SPIKE; launchctl kill SIGSTOP $SPIKE; $C --exec-after-send $CS hello & sleep 3; launchctl kill SIGCONT $SPIKE; wait; sleep 1; tail -n 2 $SLOG` | **the property c rests on.** On the terminal: a job number, `sent as the unsigned tool; becoming the signed one by exec`, `waiting 10 s, sending nothing`, the job's `done` line. In the log: `refused: requirement`. **Stop** if it says `passed`: XPC takes the sender from the process id when the message is delivered, not from the token it was sent with, c does not close the exec finding as read, and nothing more is built before the designer has read the lines. If it says only `ended before a message`, write it down and go on: the request did not survive the `exec`, which shows nothing either way, and the designer says what to try next |
| 6 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $CS`, then `$CS hello`, then sign `$CS` again as in step 1 | the prompt as 1; then as 4: the requirement's `entitlement` term refuses the entitlement. If it says `answered`, write it down: the language or XPC does not take the term, and the requirement loses it |
| 7 | `codesign --force --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CS`, then `$CS hello`, then sign `$CS` again as in step 1 | **to see**, for Q1: `answered: hello` is what the designer expects (no term for the hardened runtime); write down which |
| 8 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID.other --sign $IDENTITY $L`, then `launchctl kill SIGTERM $SPIKE; sleep 1; $CS hello`, then sign `$L` again as in step 1 and `launchctl kill SIGTERM $SPIKE` | the sender refuses the answer: `the listener does not satisfy its requirement`. New in `$SLOG`: the listener's start and `passed`. XPC checks what a side receives, so the listener under another identifier still gets the signed sender's message and answers it; the sender drops the answer |
| 9 | `$CS prompt`, touch | the system's prompt for Touch ID with the words `xpc spike: a prompt from a launch agent`; then `answered: done`. **To see**: no prompt and an error means a launch agent cannot ask for presence: **Stop** after the undo; the designer reads the lines |
| 10 | `$CS keychain` | `answered: read back, deleted`; no dialog. **To see**, as 9 |
| 11 | `launchctl bootout $SPIKE`, then `$CS hello` | no output; then `the service is not there`: what pledge sees on a Mac without the service |
| 12 | `pgrep -fl xpc-spike`, then `security find-generic-password -s xpc-spike` | nothing; then `The specified item could not be found in the keychain.` |
| 13 | `make clean` | `build/` is gone |

What a step shows in `$SLOG` is the lines new since the step began. A
`tail -n` reads older lines as well: a step 5 that wrote nothing would show
step 4's `refused: requirement`. The operator's run marks the log before each
step and prints only what is new.

What a run leaves when it stops early: the listener's job, until
`launchctl bootout $SPIKE` (no output, or `No such process` if it is gone
already); a stopped listener, which the bootout ends as well; and the
spike's keychain item if step 10 stopped between its add and its delete,
which `security delete-generic-password -s xpc-spike -a probe` removes. Run
those three, then `make clean`, before a next try.

## Consequences

### Of the landed socket transport, what is kept and what goes

pledge's side (procession `f14ad51`):

- **Kept**: the listening socket that no path leads to, pledge's check of
  the listener by its process id, the reset taken as pledge's end, and their
  tests. It stays the transport for a holder pledge starts as its child: the
  holder in files and the fake.
- **Goes**: nothing. On a Mac with `key_holder_service`, pledge no longer
  starts a holder; the code path for XPC is added beside it.

The holder's side (procession `3ea5b9f`):

- **Kept**: `CALLER_ID` and `make program`'s refusal without it, the team
  and identifier in `SigningTeam.swift`, the requirement's text (now handed
  to XPC instead of checked by the holder), the holder's check of its own
  signature, the fake's socket entry and the tests of the protocol over it.
- **Goes from the real holder**: the socket as its standard input
  (`mac/src/Entry.swift` stays for the fake only), the reading of the
  caller through `LOCAL_PEERTOKEN` (`mac/src/real/CallerSignature.swift`),
  its judgement (`mac/src/Caller.swift`) and their tests
  (`mac/tests/CallerTests.swift`), the fake's stand-in for them
  (`mac/src/fake/FakeCaller.swift`), and the test tool's
  `--exec-after-connect`. Under Q1 b, the reading and the judgement stay,
  fed from the message's token.

### The pieces to build, in order

Each is one piece of work for the mayor to turn into a bead; each waits on
the one before it unless it says otherwise.

1. **The spike** (`mac/spike/`, `make spike`), as above. Swift only; not
   compiled in the guest.
2. **The operator runs the spike** and records it. If step 5 says `passed`,
   or 9 or 10 fail, nothing below is built: the designer reads the lines
   first.
3. **The holder under c** (`crates/p-ledge/mac`): the argument, the Mach
   service, the requirement on each connection, one frame per message, one
   call pending in the process, the uid check, the end with the last
   connection, the diagnosis lines and the log, `make agent` and the property list, `make
   drive` with `TEAM_ID` and `HOLDER_ID`, the tool's `--exec-after-send` and
   `wait`, what goes above, the spike removed; `holder-for-a-mac.md` with
   the hand test above in place of "Who the holder answers" and the changes
   to the other steps. Under Q1 b the message's token check as well.
4. **pledge under c** (`crates/p-ledge`): `key_holder_service`, the libxpc
   module, pledge's own team, the requirement on the holder, the start as a
   connection, the end, the words for a missing service;
   [`../SPEC.md`](../SPEC.md) section 8 and
   [`../doc/holder-protocol.md`](../doc/holder-protocol.md) section 2. Can be
   built beside 3 once 2 has passed; type-checked only in the guest.
5. **The first approval on a Mac** ([`../doc/first-approval-on-a-mac.md`](../doc/first-approval-on-a-mac.md))
   with `key_holder_service`: its setup bootstraps the two agents from
   `mac/build/` and boots them out at its end. With 4.
6. **The operator's hand test**: the first signed run with the section
   above, then the first approval on a Mac, on the commit that lands 3 to 5.
7. **The package's part** (L8, with the package for persons): the two
   property lists in `/Library/LaunchAgents/`, their bootstrap and removal,
   `key_holder_service` in the person's `config.json`, and under Q1 a the
   signing step's refusal of a pledge without the hardened runtime.

### What the pages say when it is built

- **`holder-protocol.md` section 2**: two transports for the same bytes, the
  socket to a child (the holder in files, the fake) and XPC to the Mac
  holder's service, one frame per message; the Mac holder serves only
  messages XPC let through against pledge's requirement. Sections 3 to 9
  stay version 1.
- **`holder-for-a-mac.md`**: the holder as a launch agent, the argument, the
  property list, the build's values, the hand test above.
- **`keys-on-a-mac.md` section 3.3**: "only the key holder can read the
  handle, and it acts only on connections whose messages XPC checked against
  pledge's requirement by the token they were sent with". Attack 16 names that as what stands,
  and under Q1 a the limit of step H.
- **`../SPEC.md` section 8**: `key_holder_service`, the check built, and
  shown once step 6 is recorded.

### What waits on it

The operator's hand test of part 9 and the second hand check of
[`city-mail-as-a-procession-service`](../../../doc/adr/city-mail-as-a-procession-service.md)
(its roll-out step 9), that draft's acceptance, any raised automatic
ceiling, and the seal of
[`pledge-state-files-against-a-file-alone-widens-nothing`](pledge-state-files-against-a-file-alone-widens-nothing.md),
which travels as one more pair of operations over this transport. Until
step 6 is recorded, no automatic ceiling is raised on the strength of the
holder's check, and the socket build's check is described as it is: built,
not shown, and expected not to hold against `exec`.

What this decision leaves open, on purpose, as the accepted ADR did: a fault
in pledge itself gets every key (attack 4 of `keys-on-a-mac.md`); the
developer identity signs whatever is pledge (attack 6); no program but
pledge uses a key directly. New with c: a program of the account can boot
the agents out of its own session, so that pledge does not start; it can
end pledge anyway, and gains no signature.

### Not verified

Nothing here was run, and no Mac was used. Every statement about XPC,
`launchd` and the requirement language is read from Apple's documentation
and headers as the designer knows them, not from source and not on a Mac:

- that `xpc_connection_set_peer_code_signing_requirement` checks a message
  against the audit token the kernel stamped on it when it was sent, and not
  the process id when it is delivered (spike step 5); whether it checks every
  message or a connection's first is not known and not shown;
- that a child made by `fork` gets none of its parent's port rights but the
  special ports (read from XNU, not run), on which a check of the first
  message being enough rests;
- that XPC checks only what a side receives, so that pledge's version
  request reaches a service of another identifier (spike step 8);
- that a message survives its sender's `exec` long enough for that to be
  tested at all (spike step 5's third outcome);
- that the requirement language's `entitlement` term works there (step 6),
  and that it has no term for the hardened runtime (step 7, Q1);
- that a launch agent of the GUI session can ask for user presence and use
  the file-based login keychain with an access list naming it, as the holder
  does as a child of pledge today (steps 9 and 10);
- that `xpc_connection_get_euid` gives the sender's effective uid, and that
  a session reached over `ssh` does not reach the GUI session's service;
- that `launchctl bootstrap` takes a property list from `mac/build/`, that
  `launchctl kill SIGSTOP` stops the job's process, and that
  `ThrottleInterval` 1 restarts a quickly ended holder at once;
- that `xpc_connection_send_barrier` runs only after the message is with the
  kernel;
- the cost of the pieces, which is the designer's estimate, not measured.
