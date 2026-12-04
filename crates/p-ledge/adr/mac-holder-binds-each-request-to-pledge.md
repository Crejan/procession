---
id: mac-holder-binds-each-request-to-pledge
title: On a Mac the key holder is a launchd service in an app-like bundle with a Developer ID provisioning profile, reached over XPC, and keeps its items in the data protection keychain; XPC delivers only what a sender satisfying pledge's code signing requirement sent, and pledge checks the holder's the same way
date: 2026-12-03
status: proposed
supersedes: [mac-holder-answers-only-an-allowed-caller, mac-key-handles-and-the-identity-on-the-same-mac]
---

# On a Mac the key holder is a launchd service in an app-like bundle with a Developer ID provisioning profile, reached over XPC, and keeps its items in the data protection keychain; XPC delivers only what a sender satisfying pledge's code signing requirement sent, and pledge checks the holder's the same way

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

The operator then answered the five questions of
[`pledge-state-files-against-a-file-alone-widens-nothing`](pledge-state-files-against-a-file-alone-widens-nothing.md)
on 2026-12-03, 22:00 UTC. Of them, verbatim:

> Q2: b, the data protection keychain, as Apple intends it: the holder moves
> into an app-like bundle with a Developer ID provisioning profile, and this
> is done together with the move to XPC (my choice c on the exec finding), one
> restructuring of the holder, not two. The experiment on my Mac comes first;
> the steps for it, complete, from the designer.

This draft works both out as one restructuring: the holder becomes a
`launchd` service reached over XPC, its program lives in an app-like bundle
with a Developer ID provisioning profile, and every item it keeps lies in
the data protection keychain under the holder's access group. It supersedes
two accepted ADRs as a whole:
[`mac-holder-answers-only-an-allowed-caller`](mac-holder-answers-only-an-allowed-caller.md),
whose channel (a listening socket pledge hands its child) is what c replaces,
and
[`mac-key-handles-and-the-identity-on-the-same-mac`](mac-key-handles-and-the-identity-on-the-same-mac.md),
whose way A (the file-based login keychain with an access list) is what Q2 b
replaces. Everything of either that stays is stated again below, so that
once this draft is accepted neither need be read. The operator answered its
one question, Q1, on 2026-12-03 with a rule: which of two options holds
depends on what the spike's notarized step shows (Q1 below).

There is no state between the two: the holder that lands is the bundled
`launchd` service with the data protection keychain. It starts with an empty
group and moves nothing an earlier build made (QM, decided a on 2026-12-04).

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
  and, without the hardened runtime, the subject of Q1. So a connection whose first message
  came from pledge carries only pledge's messages, and one whose first
  message did not is cancelled by the holder. This holds as long as pledge
  never replaces itself by `exec` while it holds a connection to the holder.
  Telling the two checks apart on a Mac would need a second sender on one
  connection, which libxpc's public interface does not offer; the spike has
  no step for it.
- The same call on the client side makes pledge talk only to a service whose
  signature satisfies pledge's requirement.

### What the operator's Mac showed

The operator ran `spike/run.sh` twice on 2026-12-04, macOS 27.2.1 on arm64.
The first run, procession `1e21c35`, did the spike, its notarized step and
the experiment; the experiment's profile was installed on that Mac by a
double click as well as embedded in each bundle, and the experiment stopped
at E10. The second run, at 17:50 UTC, was the experiment alone
(`--experiment-only`), on the commit named `86fcd04` with `HEAD` `46cd953`,
between which nothing under `crates/p-ledge/mac` differs, on macOS build
26B131, with the installed copy removed (the operator's answer: none
installed). It went through E1 to E13 and ended `experiment: go on`. In
neither run did the operator see a dialog or prompt that the script did not
announce; in the second, the keychain did not ask either where the script
announced its prompt for `codesign` (below). What the runs showed, which
the sections below rest on:

- **XPC judges the message, not the process.** Step 5: a request sent by the
  unsigned sender, which then became the signed one by `exec`, was refused
  by the requirement. That is the property c rests on. An unsigned sender
  (4) and one with `get-task-allow` (6) were refused; one signed by the team
  without the hardened runtime was answered (7), since the requirement has no
  term for it. A sender refused the answer of a listener under another
  identifier (8). A launch agent of the GUI session asked for user presence
  (9) and used the file-based login keychain with an access list naming it
  (10). Without the service, the sender says so (11).
- **`notarized` does not carry for a bare executable.** The notary service
  accepted the two senders in 18 seconds and named both by their CDHash
  (N3). The listener whose requirement ends in `and notarized` refused the
  never notarized sender (N2), refused at once the notarized one never
  checked on the Mac with the network off (N4), and refused both notarized
  senders with the network on, each within 0.01 s of the sender's start
  (N5). So libxpc takes the term but does not find it true of a running,
  notarized, unstapled bare executable whose ticket the Mac does not hold,
  and does not wait for Apple's lookup of it. By the operator's rule that is
  Q1 a (below); N6 and N7 did not run. N5's check outside XPC did not run:
  its line gave `codesign` `-R==notarized`, which `codesign` refused as a
  syntax error; the form it takes is `-R=notarized`.
- **The profile.** A Developer ID profile for an explicit App ID authorizes
  `keychain-access-groups` as the team wildcard (`<team>.*`) and nothing
  beyond that, the application identifier and the team identifier; the
  profile made on 2026-12-04 expires in 2044 (E1). The bundle signed with
  all three entitlements started as a launch agent and served over XPC with
  the requirement (E5).
- **The data protection keychain.** A bare program of the team cannot add
  an item there: -34018, a required entitlement is not present (E4). The
  bundled listener added, read and changed its own item with no dialog
  (E6). The two bare senders were refused every try on that item:
  -25300 (not found) for a read without the group, -34018 for a read with
  the group, the update, the delete without and with the group, and the add
  (E7); the system did not start a copy of the bundle signed ad hoc at all
  (status 137), and the item stayed as it was (E8). No dialog came in E6,
  E7 or E9.
- **The group admits the identity, not an identifier.** A bundle that the
  team's identity signed under another identifier, with the holder's
  entitlements and the holder's profile, read, changed, deleted and added
  the holder's item (E9). The system does not compare the signing identifier
  with the application identifier the entitlements claim.
- **The bundled program cannot delete the bare one's item.** The bundled
  listener read the item the bare listener had made in the login keychain
  (an access list naming the bare listener), with the keychain's dialogs
  off, added its bytes in the group, read them back and compared them; then
  the delete of the old item was refused with -25244, "Invalid attempt to
  change the owner of this item" (E10); no dialog came. Its cleanup met the
  same status; Apple's `security delete-generic-password` deleted the item,
  with no dialog. The second run showed the same: -25244 at the old item's
  delete, `security` deleted it with no dialog, and the moved item then read
  back and was deleted by the listener. Its add in the group met no
  duplicate (-25299), nor did E6's: the first run left nothing in the group.
  The bare listener deletes an item it made itself (10).
- **The embedded profile alone carries it.** With no profile installed on
  the Mac, the bundle started the first way, with all three entitlements
  (E5), and E6, E9 and the read of E10 showed what they showed in the first
  run.
- **A Secure Enclave key whose handle lies in the group signs from the
  bundled launch agent.** The listener made a P-256 key with user presence,
  kept its handle in the group, read it back, signed after the system's
  prompt, verified the signature and deleted the item, in 17 seconds with
  the touch (E11).
- **A new signature keeps the items.** After the bundle was signed again by
  the identity with the same entitlements and profile and the listener was
  ended, the listener `launchd` started again read the item the earlier one
  had added (E12). Only the signature changed, not the program's bytes; that
  other code reaches the item is what E9 shows ("A new build of the
  holder").
- **Nothing is left after a run that went through**: the cleanup deleted no
  item, no process of the spike ran, `security` found no item, `build/` was
  gone (E13).
- **The keychain did not ask for `codesign`.** In the second run the script
  announced the keychain's prompt for `codesign` five times (E2 twice, E3,
  E9, E12) and it never came; each signature was made. The cause is not
  shown. What it means is under "The identity's key and `codesign`" below.

## Decision

### What stays of the accepted ADR on who the holder answers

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

### What stays of the accepted ADR on key handles

Of
[`mac-key-handles-and-the-identity-on-the-same-mac`](mac-key-handles-and-the-identity-on-the-same-mac.md),
everything but way A stays, stated again:

- **A key's handle is kept where only the holder's code signature can read
  it, in the keychain, never in a plain file.** It is in the holder's memory
  only while it signs or stores it, and is written nowhere else.
- **pledge on a Mac is signed with the owner's developer identity** (the
  Developer ID team Atticus is signed with), with identifiers of pledge's own
  for the reader, the key holders and the dialog process.
- **The three asking keys (shared, confirmed approval, delegation) are made
  with user presence**: Touch ID, or the login password where Touch ID is not
  possible or fails. No key is made with Touch ID only, and none is bound to
  the current set of fingers.
- **For now the identity's private key lies in the login keychain of the
  owner's own Mac**, on which the owner also runs pledge; another place is a
  later ADR. Its consequences stand as that ADR states them: a program
  running as the owner that gets the identity signs a program as pledge, or
  as the holder, and what stands in the way is the identity key's own
  prompt. New with this draft: the identity also signs a program as the
  holder that carries the holder's profile, and so reaches the holder's
  access group (below, "What it leaves open").
- **Only the key holder touches the keychain.** A build without the
  identity and the hardened runtime makes and uses no key.

### The identity's key and `codesign`

The accepted ADR puts the bar in the access list of the identity's own key:
`codesign` asks for the keychain password before it uses the key, "as long
as 'Always Allow' was not pressed for it and no partition list lets it pass
unasked. If it passes unasked, nothing stands between a program of the
owner and the identity. Both are the owner's to keep: this ADR sets no such
setting and cannot see it." `../../../doc/mvp-install.md` section 2 says
what the setting is to be, for the release: the private key's Access
Control in Keychain Access set to "Confirm before allowing access", with no
program listed.

In the second run on the operator's Mac the keychain did not ask in any of
the five signatures the script announced it for. That is the case the
accepted ADR names: as long as it holds, any program of the owner's account
signs with the identity through `codesign` unasked, because an access list
that names `codesign` trusts that program, not the one that starts it. On
that Mac E9's kind of program (the identity's signature, the holder's
entitlements and profile, any identifier) and a pledge signed under pledge's
identifier are then made by any program of the account without the owner
being asked, and E9's thief was made so. Nothing in the design changes by
it: it names no new path, and what this draft says of attack 6 holds with
the bar as the owner keeps it. What changes is whether the bar was there on
2026-12-04; why the keychain did not ask is not shown (an earlier Always
Allow, an import that named `codesign`, "Allow all applications", or a
partition list are each possible, and nobody has looked).

On a person's Mac nothing changes directly: it holds no identity. What
rests on the owner's Mac being clean (the accepted ADR) rests on that bar
as well: a program the identity signed there unasked, brought to a person's
Mac and run by a program of that person's account, is pledge or the holder
there too.

The hand test (rows B, F, G, I, J) and the first signed run expect the
keychain's prompt. Where it does not come, the step's other words still
decide the step: the run writes `no prompt` down and goes on, since nothing
it shows of the holder rests on the prompt; the access list is the owner's,
as `../../../doc/mvp-install.md` section 2 says for the release.

What goes: way A, the item of the file-based login keychain whose access
list names the holder, and with it the two keychain calls deprecated since
macOS 10.10 (`SecTrustedApplicationCreateFromPath`, `SecAccessCreate`) that
the accepted ADR named as the reason to move to way B one day. The hand
checks of 2026-11-24 (commit 7f1680d, macOS 27.2.1) stay what they showed of
way A; that way B was refused for a plain program with -34018 is the reason
for the bundle below.

### The bundle and its profile

- **The holder's program lives in an app-like bundle**:
  `pledge-key-holder.app/Contents/MacOS/pledge-key-holder`, with
  `Contents/Info.plist` (`CFBundleIdentifier` the holder identifier,
  `CFBundleExecutable` `pledge-key-holder`, `CFBundlePackageType` `APPL`,
  `CFBundleInfoDictionaryVersion` `6.0`, a version) and
  `Contents/embedded.provisionprofile`. It has no window and no Dock icon of
  its own; the system's presence prompt is the only thing it shows.
- **The profile** is a Developer ID provisioning profile from the team's
  developer account, for an explicit App ID whose bundle identifier is the
  holder identifier. The operator makes the App ID and the profile in the
  account, one pair per holder identifier: one for the release, one for the
  hand checks (below). An agent never does a step in the account.
- **The bundle is signed as a bundle**, Developer ID Application of the team,
  hardened runtime, timestamp, with exactly three entitlements, every value
  built from the team and the holder identifier:
  `com.apple.application-identifier` `<team>.<holder identifier>`,
  `com.apple.developer.team-identifier` `<team>`, and
  `keychain-access-groups` with the one group `<team>.<holder identifier>`.
  The profile authorizes all three: it lists `keychain-access-groups` as the
  team wildcard, and the bundle started with them (experiment E1, E5, on
  2026-12-04). The second way of step E5, without `keychain-access-groups`,
  is not needed.
- **The holder's check of its own signature** (`mac/src/BuildSignature.swift`)
  changes from "no entitlement" to "exactly these entitlements with these
  values": any other entitlement, a missing one or another value makes the
  build make and use no key, as a build without the hardened runtime does.
  The three that let code in stay refused by name.
- **The code signing identifier is the bundle identifier**, so pledge's
  requirement on the holder (below) and the holder's designated requirement
  are what they are for the bare program today.
- **The dialog program and pledge stay bare programs**: neither touches the
  keychain, and neither gains an entitlement.

### The data protection keychain

- **Every item the holder keeps** (each key's handle and description with
  their tags, the holder's own secret, and the latest seal of
  [`pledge-state-files-against-a-file-alone-widens-nothing`](pledge-state-files-against-a-file-alone-widens-nothing.md))
  is a generic password item of the data protection keychain
  (`kSecUseDataProtectionKeychain` true), in the access group
  `<team>.<holder identifier>` (`kSecAttrAccessGroup`, given in every query),
  with the accessibility "after first unlock, this device only"
  ([`mac-keys-after-first-unlock`](mac-keys-after-first-unlock.md)) and never
  synchronizable. Service and account names stay as they are.
- **The keys stay what they are**: made in the Secure Enclave with the same
  rules, each handle (the key's data representation) kept in an item as
  today. No key is made permanent in the keychain; `mac/src/real/SecureEnclaveSigner.swift`
  does not change.
- **The tags stay** ([`mac-holder-tags-its-own-keys`](mac-holder-tags-its-own-keys.md),
  accepted, unchanged): every item made for a key carries its tag, checked at
  every list and every use. In the access group no program can add an item
  but one the team's identity signed with the group among its entitlements
  and a profile of the team that authorizes it, under any identifier
  (experiment E9). The tag is a second line behind the group against what the
  group does not hold, but not against such a program: it reads the holder's
  own secret from the same group (the identity, below).
- **What this gives**, by Apple's text as quoted in the seal draft (TN3137,
  `kSecAttrAccessGroup`, read there on 2026-12-03; not read again for this
  draft, because Apple's pages could not be reached from the guest): a
  program that is not in the group can neither read, nor change, nor delete
  an item, and cannot add one in it. That is attack 15 of
  [`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md) closed for every
  program but one the identity signed with the group: no delete that ends a
  key, no planted secret. On the operator's Mac (E7, E8) every try of a
  program without the group was refused: -25300 for a read without the
  group, -34018 for the read with it, the update, both deletes and the add.
- **Both holder processes** (asking, automatic) run the same bundle, so they
  share the group, as they share the login keychain today.
- **The keychain's dialogs** were turned off for the holder because an access
  list could ask the person; the data protection keychain has no access list
  and asks nothing (no dialog came in E6, E7, E9 or E10 on the operator's
  Mac). The call that turns them off (`SecKeychainSetUserInteractionAllowed`
  in `mac/src/real/LoginKeychain.swift`) goes: the holder reads no
  file-based item any more (QM a).

### The items an earlier build made

- **The restructured holder starts with an empty group** and never opens the
  file-based login keychain (QM a, below). It moves nothing, reads no item an
  earlier build made, and has no code for either.
- **A Mac whose earlier holder made keys is set up again**: new keys, approved
  again. The person removes the earlier build's items with the `security`
  lines of `holder-for-a-mac.md` (its undo, steps 42 and 43: find each item
  of the four services `pledge-key-holder.key`, `.handle`, `.ended` and
  `.secret`, delete it by its service and account, until none is found).
  Those lines reach only the file-based keychain: on the operator's Mac
  `security find-generic-password` did not find the item in the group (E7),
  so they cannot touch the restructured holder's items, which keep the same
  service and account names.
- **What the experiment showed of a move**, the record QM was decided on:
  the bundled program of the same team and identifier read the bare one's
  item unasked, with the keychain's dialogs off, and its delete of that item
  was refused with -25244, "Invalid attempt to change the owner of this
  item", after the add, the read back and the comparison had succeeded
  (E10, on the operator's Mac, no dialog); Apple's `security` tool deleted
  it. The cause of -25244 the record does not show and no page the designer
  read says; with no move it decides nothing.
- **Whether any installation has such items**: the package for persons is
  not built, and the hand checks remove the keys they make, so the record
  names none. No approval has gone through a signed holder yet
  ([`../SPEC.md`](../SPEC.md), the opening). The operator's own Mac, if a
  hand check there left keys, is set up again as any other.

### QM. The items an earlier build made

**Decided: a**, by the operator on 2026-12-04, as the mayor relayed it:

> QM: a, answer of the operator 2026-12-04. No migration: the new holder
> starts with an empty group and never opens the login keychain; a Mac whose
> earlier holder made keys gets new keys and a new approval, and
> holder-for-a-mac.md names the security lines that remove the old items.

What followed from it: no move code in piece 5 (below), no call that turns
the keychain's dialogs off, and the file-based keychain is not opened by the
restructured holder at all. The experiment's `move` and `moved-check` verbs
stay in the spike for the rerun (they show what the record above rests on)
and go with the spike.

The options as they were weighed, kept as the record:

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| **a. No move** (decided): the restructured holder starts with an empty group and never opens the login keychain; a Mac whose earlier holder made keys is set up again, and `holder-for-a-mac.md` gives the `security delete-generic-password` lines that remove the old items | a new setup (new keys, approved again) on each Mac that has such keys; none is known | nothing in the login keychain, planted or not, ever enters the group; no move code and no call that turns the keychain's dialogs off | old items on a Mac until the person removes them; the holder no longer reads them |
| **b. Copy, leave the old**: the move without its delete; an item in the group marks it done, and the holder never opens the login keychain again | the move's code and its hand step | the keys of an earlier build, without a new setup | every such key keeps its handle, and the holder its secret, in the login keychain under the old access list until the person deletes them; a secret planted there before the move moves in |
| **c. Copy, and the person deletes the old items** with `security delete-generic-password`, as the spike's undo did | b, and one step for the person, which showed no dialog at the spike's undo on the operator's Mac | as b, and the old items are gone once the person has done the step | as b until then |

### A new build of the holder

With QM the operator asked whether an update of the holder still reaches
its items, and was told yes: the items belong to the group, not to one
build, so a new build with the same team, bundle identifier and profile
reaches them, and only a change of team or App ID means a new setup. That
holds, with the conditions below. What a build reaches is decided by the
group its entitlements claim and the profile that authorizes them, not by
its code signature's hash:

| A new build changes | Its items | Source |
|---|---|---|
| nothing but its code, signed again by the same identity, same entitlements and profile | reached | E9 shows the kind (another program, signed by the identity under another identifier with the group and the profile, read and changed the item); E12 shows the same bundle signed again and started again reading what it had added (on the operator's Mac, 2026-12-04, second run); E12 changed the signature, not the program's bytes, so that other code reaches the item rests on E9 |
| the profile, made new for the same App ID and certificate (renewed or replaced) | reached | reading: the profile authorizes the team wildcard (E1), the item carries the group, not the profile; not shown |
| the Developer ID Application certificate, a new one of the same team | the build does not start with the old profile; with a new profile made for the new certificate, reached | reading: a profile is made for one certificate (account step 3), and the system kills a program whose restricted entitlements no profile of its signature authorizes (E8 shows that for an ad hoc signature, not for another certificate); pledge's requirement on the holder and the holder's on pledge name the team and the identifier, not the certificate ("What identifies pledge") |
| Developer ID to development signing | the build refuses itself | a development profile brings `get-task-allow`, which the holder's check of its own signature refuses by name ("The bundle and its profile"); the hand checks have an identifier and group of their own ("The release and the hand checks") |
| the group's name, for example by another rule for it in the code | not reached | the item carries the group it was added in and every query gives the group ("The data protection keychain"); E7 shows a query for the group from a program without it refused; the case itself is reading |
| the holder identifier, so the App ID | not reached | the group is built from it, `<team>.<holder identifier>`; that is this draft's rule, not the system's: E9 shows the system does not compare the identifier with the group |
| the team | not reached | the group begins with the team, and a profile of another team does not authorize it (reading, E1) |
| service or account names, the accessibility, or `kSecUseDataProtectionKeychain` in its queries | not found, as reading of `SecItemCopyMatching` says: the attributes of a query are matched | this draft keeps them as they are ("The data protection keychain") |
| the entitlements beyond the three | the build makes and uses no key | the holder's check of its own signature ("The bundle and its profile") |

A key's handle stays usable by a new build: the Secure Enclave gives a
signature to whoever presents the handle, whatever program it is (hand
checks 3a to 3c of 2026-11-18 and 2026-11-20,
[`mac-key-handles-in-the-keychain`](mac-key-handles-in-the-keychain.md)), and
the tags rest on the holder's secret, which lies in the same group
([`mac-holder-tags-its-own-keys`](mac-holder-tags-its-own-keys.md)).

So a new release whose certificate was renewed embeds a profile made for
that certificate; it needs no new setup. Whether an installed holder starts
once its certificate or its profile has expired is not known ("What it
leaves open", below). No further test of the update path: E9 and E12
together show the case an update is, E9 other code under the identity's
signature, E12 a new signature of the same bundle.

### The release and the hand checks

- **The release's holder identifier** is fixed with the package for persons
  (`../SPEC.md`, open points of step 4); its App ID and profile are made then,
  and the signing step embeds the profile.
- **The hand checks' holder identifier is fixed as well**, no longer one per
  run: a holder runs only with a profile for its identifier, so the first
  signed run, the hand test below and the first approval on a Mac use one
  `CALLER_ID` the operator chose once, with `HOLDER_ID=$CALLER_ID.holder` and
  an App ID and profile for that `HOLDER_ID`. Its items are given only to a
  holder of the same team and identifier, so they never reach a person's
  keys; each run removes the keys it made, as today.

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

The requirement language has no term for the hardened runtime: on the
operator's Mac (macOS 27.2) `csreq` refuses a requirement with `runtime` and
compiles one with `notarized`. Whether the requirement gains `and
notarized`, which by Apple's rules for notarization holds only of code
signed with the hardened runtime, is Q1; the spike's notarized step decided
it: a (N5, on 2026-12-04). Under c with notarized the line `and notarized` follows the
`identifier` line; the three entitlement lines stay, since the notary
service accepts the two exceptions of the hardened runtime among them.

### Q1. pledge's hardened runtime

Without the hardened runtime, `DYLD_INSERT_LIBRARIES` and libraries of
another team load into pledge: a program of the account that starts such a
pledge runs its own code inside a process that satisfies the requirement.
That needs a pledge signed by the team, under pledge's identifier, without
the hardened runtime. The release signs pledge with it, and a hand check
signs its tool under an identifier of its own run, so such a pledge exists
only if the team's identity signs one (attack 6 of
[`../doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md): the identity signs
whatever is pledge).

**The operator's answer**, on 2026-12-03, 22:26 UTC, verbatim:

> Q1: check the notarized term first. On my Mac (macOS 27.2) csreq compiles
> a requirement with notarized and refuses one with runtime. Apple notarizes
> code only with the hardened runtime (and without get-task-allow), and
> ci/package/sign-mac.sh already notarizes and staples every release. So a
> requirement of Developer ID, team, identifier and notarized may demand the
> hardened runtime the way Apple intends it. Not known: whether the peer
> requirement of XPC evaluates notarized against a running process; whether
> it holds without network (a bare executable cannot be stapled, only its
> package); what it costs for a test build of pledge. The designer adds a
> step for it to the spike before I run it: a sender signed with the
> hardened runtime and notarized passes, the same sender signed but not
> notarized is refused, and, if it can be done, the notarized one offline.
> If notarized carries: c with notarized. If not: a.

Option b of the earlier form (the holder reads the message's audit token
through an interface that is not public) is no longer one of the two.

**Why `notarized` can stand for the hardened runtime.** Read on Apple's
pages on 2026-12-03, from the guest: "Resolving common notarization issues"
says that the notary service refuses an executable without the hardened
runtime ("The executable does not have the hardened runtime enabled."), one
with `com.apple.security.get-task-allow`, one without a secure timestamp and
one not signed with a Developer ID certificate. "Customizing the
notarization workflow" says that the service makes a ticket for the file
submitted and for each file nested in it; that tickets are made for
standalone binaries but cannot be stapled to them, only to an app, a
bundle, a disk image or a flat installer package; that Gatekeeper finds an
unstapled ticket online, and a stapled one without the network; and that
it asks for at most 75 submissions a day. As the designer knows the format,
not read there: a ticket names code by its code directory hash (cdhash), and
the code directory holds the signature's flags, the hardened runtime's
among them, so a pledge the team signs again without the hardened runtime
has a cdhash no ticket names. Step N6 shows that.

`ci/package/sign-mac.sh` signs pledge with the hardened runtime and already
refuses a pledge without it (its step 4 reads `flags=0x10000(runtime)` back);
it notarizes and staples the package, not pledge: the installed pledge is a
bare executable with no ticket stapled to it. That is the case of the
spike's notarized sender, which is notarized in a ZIP archive and cannot be
stapled either. Whether installing a stapled package leaves the tickets of
the programs in it on the Mac, the step does not show.

**What the decision hangs on.** The step is "The notarized step" of the
spike, below. The designer reads "notarized carries" as: the term is taken,
holds of the running sender, binds the hardened runtime, and holds without
the network once the Mac has checked the ticket with it; without that last
point pledge would stop on every Mac that is offline when pledge starts.

| What the step shows | Q1 |
|---|---|
| N2: the sender never notarized is refused; N5: both notarized senders pass; N6: the notarized sender signed again without the hardened runtime is refused; N7: it passes with the network off | **c with notarized** |
| N2: the listener says `the requirement is not taken` | **a**: libxpc does not take the term |
| N2 or N6 says `passed` | **a**: the term does not hold there what it says |
| N5 refuses a notarized sender (N3 said `Accepted`) | **a**: XPC's check does not find the ticket of a running process |
| N7 refuses, or gives no answer within its time | **a**: every check needs the network |
| N3 not `Accepted`, N5 passes one sender and refuses the other, or anything a step does not name | **back to the designer** |

N4 (the never checked sender, the network off) decides nothing; it says
whether a pledge new on the Mac, after every update, needs the network for
its first connection to the holder. The run writes it down.

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| **c with notarized**: the holder's requirement gains `and notarized` | every build that is to pass the holder's check is notarized before it is run: per build one submission, the minutes N3 measures, the network, and the notary profile in that Mac's keychain; so the hand test's tool and the pledge of the first approval on a Mac as well. Apple asks for at most 75 submissions a day. Under N4's second outcome, a new pledge's first connection needs the network | every program of the account, also a pledge the team signed without the hardened runtime | a pledge the team signs with the hardened runtime and has notarized: attack 6 as it stands. Apple's ticket lookup stands in the path of pledge's start where the Mac has not kept the ticket |
| **a**: the requirement as above; the hardened runtime is a property of how pledge is signed, and the holder's page says that the holder does not check it | nothing to build: `sign-mac.sh` step 4 already refuses a pledge without it | every program of the account but a pledge the team signed without the hardened runtime | that pledge lets code in. Step H of the hand test shows it answered, as the known limit |

No recommendation of the designer's stands beside the operator's rule; the
step's lines decide between the two.

**What the step showed**, on the operator's Mac on 2026-12-04 (procession
`1e21c35`, macOS 27.2.1): N2 refused the never notarized sender; N3
`Accepted` after 18 seconds, its log naming both senders by their CDHash; N4
refused the notarized sender never checked on the Mac, with the network off,
at once; N5 refused both notarized senders with the network on, each within
0.01 s of the sender's start. By the table that is **a**: XPC's check does not
find the ticket of a running, notarized, unstapled bare executable whose
ticket the Mac does not hold, and does not wait for Apple's lookup; that is
the state of every pledge new on a Mac, after each install and update, unless
something else has put its ticket there first. Whether XPC's check passes a
sender whose ticket the Mac holds (fetched by another check, or left by the
install of a stapled package) the run does not show; c with `notarized`
would rest on it for each new pledge, by a path no step showed, so it does not
carry in the sense above. N5's check outside XPC did not run (its line had
`-R==notarized`, a syntax error to `codesign`); it would have said whether a
check outside XPC finds the ticket online, not what XPC does with a ticket
the Mac holds, and the table does not rest on it. N6 and N7 did not run.
Under a the holder's requirement is the one above, without `notarized`;
pledge's hardened runtime is a property of how it is signed
(`ci/package/sign-mac.sh` step 4 refuses a pledge without it), and step H of
the hand test shows the known limit, which spike step 7 already showed: a
sender the team signed without the hardened runtime is answered. Whether
`notarized` holds of a stapled bundle, nothing here needs.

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
- **Installed by the package for persons**: the bundle at a root-owned path
  the package fixes, and the two property lists in `/Library/LaunchAgents/`,
  owned by root and not writable by the person, each naming the program
  inside the bundle (`.../pledge-key-holder.app/Contents/MacOS/pledge-key-holder`). `launchd` loads them into the GUI
  session of every person who logs in; each person gets their own two
  processes, with their own login keychain, and only when their pledge
  sends to them. The package's install step bootstraps them into the
  session of a person logged in at the time
  (`launchctl bootstrap gui/<uid> <plist>`); otherwise they load at the next
  login. Taking the package away boots them out and removes them.
- **For a hand check** the property list is made in `mac/build/` by the
  Makefile, with the absolute path of the program inside
  `build/pledge-key-holder.app`, standard error to a file in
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
commit that lands the restructured holder. It replaces the section "Who the
holder answers" of the first signed run in
[`../doc/holder-for-a-mac.md`](../doc/holder-for-a-mac.md) and the hand test
of the accepted ADR; the build's page is checked against it. Record the
date, `git rev-parse HEAD`, `sw_vers` and what each step showed.

From the root of the checkout, in zsh. The four `...` are the operator's;
everything else is set from them. `CALLER_ID` is the one fixed for hand
checks ("The release and the hand checks"), and `PROFILE` the Developer ID
profile the operator made for `$CALLER_ID.holder`:

```sh
cd crates/p-ledge/mac
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name in: security find-identity -v -p codesigning
CALLER_ID=...   # the identifier fixed for hand checks, in reverse-DNS form
PROFILE=...     # the full path of the profile downloaded for the App ID $CALLER_ID.holder
HOLDER_ID=$CALLER_ID.holder
make clean && make drive TEAM_ID=$TEAM HOLDER_ID=$HOLDER_ID && make agent HOLDER_ID=$HOLDER_ID
HAPP=$PWD/build/pledge-key-holder.app
H=$HAPP/Contents/MacOS/pledge-key-holder
HENT=$PWD/build/pledge-key-holder.entitlements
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
(`make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID PROFILE=$PROFILE`), which
makes the bundle `$HAPP` with the profile in it and the entitlements file
`$HENT`, and signed in its steps 3 and 5 as a bundle:
`codesign --force [--options runtime] --timestamp --entitlements $HENT --sign $IDENTITY $HAPP`.
Its step 8 then shows the three entitlements of "The bundle and its
profile", with the team and `$HOLDER_ID` in their values.

| | Command | What to see |
|---|---|---|
| A | `launchctl bootstrap gui/$(id -u) $PWD/build/$HOLDER_ID.asking.plist` | no output. Then `launchctl print $AGENT`: among its lines `state = not running` and `program = ` with the path of `$H` |
| B | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| C | `$D list` | the unsigned tool: `the holder closed the connection before the version reply`; no prompt, no dialog. Then `tail -n 2 $LOG`: `pledge-key-holder: the caller is not allowed: it does not satisfy pledge's requirement` |
| D | `$S list` | the signed tool: `version 1, asks: true` and nothing else; no dialog. `tail -n 1 $LOG`: `serving a caller that passed as pledge`. **Stop** if C or D shows otherwise |
| E | `launchctl kickstart $AGENT; launchctl kill SIGSTOP $AGENT; $D --exec-after-send $S list & sleep 3; launchctl kill SIGCONT $AGENT; wait; sleep 1; tail -n 3 $LOG` | **the test** (step 7 of the earlier hand test). The holder is started and stopped; the unsigned tool sends its request and becomes the signed tool by `exec`, which waits 10 seconds; only then the holder goes on and reads the request, while the process that sent it runs the signed tool. On the terminal: a job number, `sent as the unsigned tool; becoming the signed one by exec`, `waiting 10 s, sending nothing`, and the job's `done` line. In the log: `the caller is not allowed: it does not satisfy pledge's requirement`, and no `serving` line after the one of D. **Stop** and write down every line if the log says `serving a caller that passed as pledge`: XPC does not check the message by the token it was sent with, and the check is not trusted. If the log shows neither line, only `a connection ended before its first message`, the request did not survive the `exec`: write it down; the step then shows nothing either way, and the spike's step 5 is what stands |
| F | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S`, then `$S list` | the keychain's prompt as B; then as C: the right team under another identifier is not pledge |
| G | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $S`, then `$S list` | as F: pledge's identifier with `get-task-allow` is refused |
| H | `codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S`, then `$S list` | under Q1 a: `version 1, asks: true`, the known limit (a pledge signed without the hardened runtime is answered); write it down. Under Q1 c with notarized: as C |
| I | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as B. `$S`, signed so, is the tool of every later step |
| J | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID.other --entitlements $HENT --sign $IDENTITY $HAPP`, then `launchctl kill SIGTERM $AGENT; sleep 1; $S list` | the prompt as B; then either the tool refuses the holder, `the key holder does not satisfy its requirement` (pledge's side of the check), or the system does not start a bundle whose identifier is not its profile's, and the tool says `the holder closed the connection before the version reply` with nothing new in `$LOG`. Both mean pledge does not take it; write down which. Then `codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP` (step 5 of the first signed run) and `launchctl kill SIGTERM $AGENT` |
| K | `sleep 2; pgrep -fl pledge-key-holder` | nothing: the holder ended with its last connection |

**Under Q1 c with notarized** the signed tool passes only once it is
notarized: after B, `$S` is notarized as the spike's step N3 does it, alone
in its ZIP archive, and its `ticketContents` names the CDHash `codesign
--display --verbose=4 $S` shows. Step I signs it again as B did, which
keeps that CDHash and with it the ticket. F, G and H are refused as C: each
signs `$S` into a cdhash no ticket names, and F and G are refused for their
own reason as well. The pledge of the first approval on a Mac is notarized
the same way after it is signed and before its run.

Steps C to J make no key and need none: a refused caller never reaches the
keychain. Where B, F, G, I or J brings no prompt of the keychain, the record
says `no prompt` and the step is judged by its other words ("The identity's
key and `codesign`"). The steps of the first signed run after this section stay as they
are, with two changes: the tool is called without the holder's path (`$S
list`, not `$S $H list`), and a step that re-signs the holder signs `$HAPP` with `--entitlements $HENT` and is followed by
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
target `spike`, removed again by the piece that lands the holder. What the
second run of 2026-12-04 ran is `mac/spike/`, the `Makefile`,
`src/BuildSignature.swift` and `src/Caller.swift` as they are at procession
`86fcd04`; the first run's differs from it only in `spike/run.sh`. The
listener registers the Mach service named by its argument, sets the
requirement above (team, `SPIKE_ID`, the three entitlements) on every
connection, and writes to its standard error, in `mac/build/spike.log`, one
line per event: `passed`, `refused: requirement`, `ended before a message`;
when it starts, `started as <name>` and, wherever a step below shows that
line, after it `requires: ` with the requirement.
On `prompt` it asks for user presence through LocalAuthentication; on
`keychain` it adds an item of the login keychain whose access list names it,
reads it back and deletes it. The sender does what the test tool does,
including `--exec-after-send` and `wait`, and requires the listener's
signature.

The operator's, on their own Mac, in a terminal of the logged-in session,
run as one script (`spike/run.sh`, "The run as one script" below), on the
commit the run is for; the script does these steps and writes the record.
Typed by hand, they are: record date, `git rev-parse HEAD`, `sw_vers` and
every step's lines, and from the root of the checkout, in zsh:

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

The `make` line prints four `swiftc` lines and `wrote build/` with the
names of both property lists and `get-task-allow.plist`.

| | Command | What to see |
|---|---|---|
| 1 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID.listener --sign $IDENTITY $L`, then `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CS` | twice the keychain's password prompt for `codesign`: **Allow**, never Always Allow; then `replacing existing signature` each time |
| 2 | `launchctl bootstrap gui/$(id -u) $PWD/build/$SPIKE_ID.listener.plist`, then `launchctl print $SPIKE` | no output from the first; then among the lines `state = not running` and `program = ` with the path of `$L` |
| 3 | `$CS hello` | `answered: hello`. `tail -n 1 $SLOG`: `passed` |
| 4 | `$C hello` | `the listener closed the connection`. `tail -n 1 $SLOG`: `refused: requirement` |
| 5 | `launchctl kickstart $SPIKE; launchctl kill SIGSTOP $SPIKE; $C --exec-after-send $CS hello & sleep 3; launchctl kill SIGCONT $SPIKE; wait; sleep 1; tail -n 2 $SLOG` | **the property c rests on.** On the terminal: a job number, `sent as the unsigned tool; becoming the signed one by exec`, `waiting 10 s, sending nothing`, the job's `done` line. In the log: `refused: requirement`. **Stop** if it says `passed`: XPC takes the sender from the process id when the message is delivered, not from the token it was sent with, c does not close the exec finding as read, and nothing more is built before the designer has read the lines. If it says only `ended before a message`, write it down and go on: the request did not survive the `exec`, which shows nothing either way, and the designer says what to try next |
| 6 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $CS`, then `$CS hello`, then sign `$CS` again as in step 1 | the prompt as 1; then as 4: the requirement's `entitlement` term refuses the entitlement. If it says `answered`, write it down: the language or XPC does not take the term, and the requirement loses it |
| 7 | `codesign --force --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CS`, then `$CS hello`, then sign `$CS` again as in step 1 | **to see**: `answered: hello` is what the designer expects (the requirement without `notarized` has no term for the hardened runtime); write down which. The notarized step decides Q1 |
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

What a run leaves when it stops early: the listener's jobs, until
`launchctl bootout $SPIKE` and `launchctl bootout $NSPIKE` (no output, or
`No such process` if one is gone already); a stopped listener, which the
bootout ends as well; and the spike's keychain item if step 10 stopped
between its add and its delete, which `security delete-generic-password -s
xpc-spike -a probe` removes. Run those, then `make clean`, before a next
try. `sh spike/run.sh --undo` does all of it.

#### The notarized step, for Q1

It runs between the spike's steps 10 and 11, in the same visit and by the same
script, and decides Q1 by the table there. It adds to the spike a second job
of the same listener, `$SPIKE_ID.notarized`, which requires of a sender what
the spike's listener requires and `notarized` as well, and three builds of the
sender that differ only in one word they print, so that each has a cdhash of
its own: `$CS` (the spike's signed sender), `$CU` (never notarized) and `$CO`
(notarized and checked first with the network off). A sender signed again
unchanged keeps its cdhash, and with it its ticket; that is why the step needs
builds of their own and not copies.

**Notarizing a bare sender.** As `ci/package/sign-mac.sh` step 7 does for the
package, with the same notary profile:
`xcrun notarytool submit FILE --keychain-profile PROFILE --wait`. The profile
is the operator's, made once in the login keychain with
`xcrun notarytool store-credentials` and an app-specific password from
account.apple.com, as
[`../../../doc/mvp-install.md`](../../../doc/mvp-install.md) section 2 says;
`sign-mac.sh` takes its name as `--profile`. The script asks for that name if
`--notary-profile` does not give it, and checks before any step that the
profile can be used. A bare executable is submitted in a ZIP archive made with
`ditto -c -k --keepParent`, the form Apple's page shows; the service makes a
ticket for each program in it. Nothing is stapled: a standalone binary cannot
be. No step prints the password or reads the keychain item; `notarytool` reads
it itself.

Typed by hand, beside the spike's values:

```sh
NOTARY=...      # the name of the notary profile, the one sign-mac.sh takes as --profile
N=$SPIKE_ID.notarized
NSPIKE=gui/$(id -u)/$N
CU=$PWD/build/xpc-spike-send-unnotarized
CO=$PWD/build/xpc-spike-send-offline
CR=$PWD/build/xpc-spike-send-no-runtime
ON='curl -sS -m 5 -o /dev/null https://www.apple.com'
```

`$ON` prints nothing while the network is up and an error while it is off.
"The network off" means Wi-Fi off in Control Centre and any network cable
out; "on" undoes that, and the step waits until `$ON` prints nothing.

| | Command | What to see |
|---|---|---|
| N1 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CU`, the same for `$CO`, then for each of `$CS`, `$CU`, `$CO`: `codesign --display --verbose=4 FILE 2>&1 \| grep -e '^CDHash=' -e '^CodeDirectory'` | twice the prompt as 1 and `replacing existing signature`; then for each of the three a `CodeDirectory` line with `flags=0x10000(runtime)` and a `CDHash=` line; the three CDHash values differ. **Back to the designer** if two are the same |
| N2 | `launchctl bootstrap gui/$(id -u) $PWD/build/$N.plist; mark; $CU --notarized hello; $CU build; new` | no output from the bootstrap; `the listener closed the connection`; `the unnotarized build`; in the log `started as $N`, `requires: ` with the requirement, `notarized` in it, and `refused: requirement`. **Q1 a** if the log says `the requirement is not taken` or `passed` |
| N3 | `mkdir $PWD/build/notarize; cp $CS $CO $PWD/build/notarize/; ditto -c -k --keepParent $PWD/build/notarize $PWD/build/notarize.zip; xcrun notarytool submit $PWD/build/notarize.zip --keychain-profile "$NOTARY" --wait`, then `xcrun notarytool log ID --keychain-profile "$NOTARY" $PWD/build/notary-log.json` with the `id:` the submission printed, and the `cdhash` values of that file's `ticketContents` | `notarytool`'s progress lines, an `id:`, and at the end `status: Accepted`; write down how many seconds it took: that is Q1's cost per test build. The log's `ticketContents` names both files, each with the CDHash N1 showed for it. **Back to the designer** at any other status or cdhash: undo, then send the log's `issues` |
| N4 | the network off; `$ON`; then `mark; $CO --notarized hello; new` | an error from `curl`; then **to see**: `answered: hello` and `passed` (the Mac takes a ticket it never checked without the network), or `the listener closed the connection` and `refused: requirement`, or `no answer within 15 s` (a new pledge needs the network for its first connection). Write down which and how long it took. Leave the network off |
| N5 | the network on; `$ON` until it prints nothing; then `mark; time $CS --notarized hello; time $CO --notarized hello; new`, then `codesign --verify --verbose=2 -R=notarized $CS` | twice `answered: hello` with its time, and twice `passed` in the log. **Q1 a** if both are refused; **back to the designer** if one passes and the other is refused (a refusal of N4 is then kept). Then what `codesign` says, **to see**: whether a check outside XPC finds the ticket; write it down |
| N6 | `cp $CS $CR; codesign --force --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CR; codesign --display --verbose=4 $CR 2>&1 \| grep -e '^CDHash=' -e '^CodeDirectory'; mark; $CR --notarized hello; new` | the prompt as 1 and `replacing existing signature`; a `CodeDirectory` line with `flags=0x0(none)` and a CDHash that is not `$CS`'s; `the listener closed the connection` and `refused: requirement`: the notarized sender signed again without the hardened runtime is refused, the case Q1 is about. **Q1 a** if it says `passed` |
| N7 | the network off; `$ON`; then `mark; $CS --notarized hello; new`; then the network on and `$ON` until it prints nothing | an error from `curl`; then `answered: hello` and `passed`: the Mac kept the ticket N5 checked. **Q1 a** at `the listener closed the connection`, `refused: requirement` or `no answer within 15 s`. With N2, N5 and N6 as they say: **Q1 c with notarized** |
| N8 | `launchctl bootout $NSPIKE` | no output |

What the step costs, besides N3's minutes: two builds of the sender more in
`make spike` and three prompts of the keychain (N1 twice, N6). The tickets
stay with Apple; they name only the cdhashes of these builds, and there is
nothing to undo for them. If the step stops early, the spike's undo below
gains `launchctl bootout $NSPIKE` (no output, or `No such process`).

#### What a builder changes in the spike for it

One piece of work in `crates/p-ledge/mac`, Swift, the Makefile and the
script below; built without a Mac, nothing of it compiled or run on one.

- **`spike/Shared.swift`**: `spikeNotarizedService`, `"\(spikeIdentifier).notarized"`.
- **The listener** takes a second argument, the word `notarized`: it then
  sets `senderRequirement` with ` and notarized` appended on every
  connection. Any other second argument, or a third, ends it with status 2
  before it registers anything. After `started as <name>` it writes
  `requires: ` and the requirement it sets, in both forms. The property
  list's template has a line for that argument.
- **The sender** takes `--notarized` before a verb the listener answers (not
  with `wait`, `build`, `direct` or `--exec-after-send`): it then connects to
  `spikeNotarizedService`, with the same requirement on the listener. A new
  verb `build` sends nothing and prints `the first build`,
  `the unnotarized build` or `the offline build`, chosen at compile time by
  `#if SPIKE_UNNOTARIZED` and `#if SPIKE_OFFLINE`, so that the three builds
  differ in their bytes. The usage line names both.
- **The Makefile**: `make spike` builds as well
  `build/xpc-spike-send-unnotarized` (`-D SPIKE_UNNOTARIZED`) and
  `build/xpc-spike-send-offline` (`-D SPIKE_OFFLINE`), and writes
  `build/$SPIKE_ID.notarized.plist`: the spike's property list with label and
  Mach service `$SPIKE_ID.notarized`, `notarized` as the program's second
  argument and the same log. The `make` line then prints four `swiftc`
  lines and a `wrote` line that names both property lists.
- **`spike/run.sh`**, the run as one script, as "The run as one script"
  below says.
- **The text**: the spike's steps, the notarized step and the experiment's
  steps are what the script does; they are kept true to what is built, and
  nothing of what they show changes with it.

### The experiment on the Mac: the bundle, its profile and the data protection keychain

What the spike shows of XPC holds for a bare program. What Q2 b adds rests
on things no page read in the guest shows and no Mac has shown yet. The
experiment shows them before anything of the restructured holder is built:

1. a program in an app-like bundle with a Developer ID provisioning profile
   is started by `launchd` as a launch agent of the GUI session, serves over
   XPC with the requirement as the spike does, and is in its keychain access
   group there;
2. it adds, reads, changes and deletes its own item in the data protection
   keychain, with no dialog;
3. another program can do none of the four with that item: an unsigned one,
   one of the same team without entitlements, a copy of the bundle signed
   ad hoc that claims the group with the holder's own profile, and Apple's
   `security` tool;
4. an item the bare program made in the file-based login keychain, with an
   access list naming it, is read unasked by the bundled program of the same
   team and identifier, moved into the group, and deleted where it was;
5. a Secure Enclave key with user presence, its handle kept in the group,
   signs from the bundled launch agent after the system's prompt;
6. an item stays readable after the bundle is signed again (a new build);
7. what the profile authorizes, and until when.

**It extends the spike** of procession `d5c1962`: the same listener and
sender, built by the same `make spike`, with more verbs, and a Makefile
target `spike-bundle` that puts the listener into a bundle. It is not a tool
of its own: the bundle is the listener's, so that what the spike shows of
XPC and what this shows of the keychain hold of one program. `spike/` is
removed by the piece that lands the restructured holder, as before.

#### What a builder builds for it

One piece of work, Swift and the Makefile only, in `crates/p-ledge/mac`;
the builder has no Mac and compiles nothing, as for the spike.

- **`spike/Shared.swift`**: the access group `"\(spikeTeam).\(spikeService)"`.
- **The listener's verbs**, each answered with one line, every failure as
  `failed at <what>: status <n> <the system's text>` (a check of the spike's
  own that fails, such as other bytes, an item that should be gone or a
  signature that does not verify, says `status 0` and what it found; an error
  of CryptoKit, or of making the access control, gives its code as `<n>` and
  its domain and description as the text):
  - `old-add`: adds a generic password item of the file-based login keychain,
    service `xpc-spike-move`, account `probe`, bytes `moved secret`, its
    access list naming this program (as the spike's `keychain` makes its
    item, without the delete); answers `old item added`.
  - `dp-add`: adds a generic password item of the data protection keychain
    (`kSecUseDataProtectionKeychain` true), service `xpc-spike-dp`, account
    `probe`, bytes `first`, `kSecAttrAccessGroup` the group,
    `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, not synchronizable;
    answers `added`.
  - `dp-read`: answers `read: ` and the bytes as text.
  - `dp-update`: sets the bytes to `second` by `SecItemUpdate`; answers
    `updated`.
  - `dp-delete`: answers `deleted`.
  - `move`: with the keychain's dialogs off, reads the `xpc-spike-move` item
    of the file-based keychain, adds its bytes as service `xpc-spike-moved`,
    account `probe` in the group (as `dp-add`), reads them back and compares,
    deletes the old item; answers `moved: the old item read unasked, the new
    one read back, the old one deleted`.
  - `moved-check`: reads `xpc-spike-moved`, looks for `xpc-spike-move` in the
    file-based keychain and finds none, deletes `xpc-spike-moved`; answers
    `the moved item reads back; the old one is gone; the moved one deleted`.
  - `enclave`: makes a Secure Enclave P-256 key with `privateKeyUsage` and
    `userPresence`, "after first unlock, this device only" (as
    `mac/src/real/SecureEnclaveSigner.swift` does), keeps its handle as
    service `xpc-spike-enclave`, account `probe` in the group, reads the
    handle back, signs 32 random bytes with it under a fresh `LAContext` with
    the reason `xpc spike: a key whose handle is in the data protection
    keychain`, verifies the signature with the public key, deletes the item
    (also when a step after keeping it failed); answers `made, kept, read
    back, signed after the presence check, verified, deleted`. The prompt
    closes after 45 seconds, as `prompt`.
  - `cleanup`: deletes every item the spike makes (the four services above
    and the spike's `xpc-spike` item) where it finds one, in both keychains;
    answers `cleaned: <n> items deleted`. A deletion that fails for another
    reason than a missing item does not keep it from the rest; the answer is
    then the first such failure.
- **The sender**: the new verbs pass through as `hello` does (`enclave` with
  the 60 seconds of `prompt`), and one verb of its own, `direct`, which
  speaks to no listener: in its own process it tries, on the data protection
  keychain's item `xpc-spike-dp`/`probe`, a read without and with
  `kSecAttrAccessGroup` the group, an update to `stranger` with the group, a
  delete without and with the group, and an add with the group; it prints
  one line per try, `<what>: status <n> <the system's text>`, or `<what>:
  done` and, for a read, `<what>: read: <bytes>`, and ends with status 0.
  `<what>` is, in the order of the tries, `read without the group`, `read
  with the group`, `update with the group`, `delete without the group`,
  `delete with the group` and `add with the group`; the add's bytes are
  `stranger`. The usage line names every verb.
- **The Makefile**: a target `spike-bundle TEAM_ID=... SPIKE_ID=...
  PROFILE=...`, which refuses without `PROFILE` or when it is no readable
  file, needs `spike`'s two programs, and writes:
  - `build/xpc-spike.app`: `Contents/Info.plist` (`CFBundleIdentifier`
    `$SPIKE_ID.listener`, `CFBundleExecutable` `xpc-spike-listen`,
    `CFBundlePackageType` `APPL`, `CFBundleInfoDictionaryVersion` `6.0`,
    `CFBundleVersion` `1`), `Contents/MacOS/xpc-spike-listen` (a copy of
    `build/xpc-spike-listen`), `Contents/embedded.provisionprofile` (a copy
    of `PROFILE`);
  - `build/xpc-spike-thief.app`: the same with `CFBundleIdentifier`
    `$SPIKE_ID.thief`, `CFBundleExecutable` `xpc-spike-send` and a copy of
    `build/xpc-spike-send`, the same profile;
  - `build/xpc-spike.entitlements`: `com.apple.application-identifier`
    `$TEAM_ID.$SPIKE_ID.listener`, `com.apple.developer.team-identifier`
    `$TEAM_ID`, `keychain-access-groups` with the one string
    `$TEAM_ID.$SPIKE_ID.listener`;
  - `build/xpc-spike-appid.entitlements`: the first two of these, without
    `keychain-access-groups`;
  - `build/$SPIKE_ID.listener.bundle.plist`: the spike's property list with
    `Program` and the first of `ProgramArguments` the program inside
    `build/xpc-spike.app`;
  - every file mode 644, the programs 755; it prints `wrote` and the names.
    A bundle of an earlier run is removed first, and the profile is copied by
    its bytes alone, without the attributes of a downloaded file.
- **The text**: this section and the steps below are the experiment's page;
  the builder keeps them true to what is built and changes nothing of what
  they show.

#### What the operator makes beforehand in the developer account

As the designer knows the account's pages; the pages were not read for
this draft (Apple's site could not be reached from the guest). Where a name
on the page differs, take the choice that fits and write down its name;
where no choice fits, stop and send the page's words to the mayor.

1. **Choose `SPIKE_ID` once**, in reverse-DNS form, for example
   `de.c-it-work.procession.dp-experiment`. The App ID's bundle identifier is
   `SPIKE_ID` followed by `.listener`. Use the same value in every run of
   this experiment.
2. **The App ID.** In a browser, `https://developer.apple.com/account`,
   signed in as the Account Holder or an Admin of the team whose Developer
   ID Application identity signs pledge. Certificates, Identifiers &
   Profiles, then Identifiers, then the `+` button. Choose App IDs, Continue;
   type App, Continue. Description: `pledge holder experiment`. Bundle ID:
   Explicit, the value of step 1 with `.listener` after it, typed out. Tick
   no capability. Continue, then Register. The list of identifiers shows it
   with the team's ten characters before it (the App ID prefix); if the
   prefix is not the team identifier, stop: the entitlements below assume it.
3. **The profile.** Profiles, then `+`. Under Distribution choose Developer
   ID (if a platform is asked, macOS), Continue. App ID: the one of step 2,
   Continue. Certificate: the Developer ID Application certificate whose
   name and expiry date are those of the identity that
   `security find-identity -v -p codesigning` lists on the Mac, Continue.
   Name: `pledge holder experiment`. Generate, then Download. A file ending
   in `.provisionprofile` is in the Downloads folder. Leave it there; do not
   open it.
4. **Nothing else**: no device to register (a Developer ID profile names
   none, as the designer knows it; step E1 shows it), no capability, no new
   certificate. The identity is the one the spike uses.

#### The steps

The operator's, on their own Mac, in a terminal of the logged-in session
(not over `ssh`), with the network up, run by `spike/run.sh` on the commit
the run is for. It follows the spike in the same visit, or runs alone
(`--experiment-only`): it builds everything itself. Typed by hand: record
the date, `git rev-parse HEAD`, `sw_vers`, and every step's lines, and from
the root of the checkout, in zsh (the four `...` are the operator's;
everything else is set from them):

```sh
cd crates/p-ledge/mac
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name in: security find-identity -v -p codesigning
SPIKE_ID=...    # the value of step 1 of the account, without .listener
PROFILE=...     # the full path of the downloaded profile, ending in .provisionprofile
make clean && make spike TEAM_ID=$TEAM SPIKE_ID=$SPIKE_ID && make spike-bundle TEAM_ID=$TEAM SPIKE_ID=$SPIKE_ID PROFILE=$PROFILE
L=$PWD/build/xpc-spike-listen
APP=$PWD/build/xpc-spike.app
THIEF=$PWD/build/xpc-spike-thief.app
ENT=$PWD/build/xpc-spike.entitlements
C=$PWD/build/xpc-spike-send
cp $C $PWD/build/xpc-spike-send-signed
CS=$PWD/build/xpc-spike-send-signed
SPIKE=gui/$(id -u)/$SPIKE_ID.listener
BARE=$PWD/build/$SPIKE_ID.listener.plist
BUNDLED=$PWD/build/$SPIKE_ID.listener.bundle.plist
SLOG=$PWD/build/spike.log
touch $SLOG
mark() { M=$(wc -l < $SLOG); }
new() { tail -n +$((M + 1)) $SLOG; }
```

The `make` line prints `rm -rf build`, four `swiftc` lines (the compiler may
warn there of the deprecated keychain calls), the spike's `wrote` line and the
`wrote` line of `spike-bundle`. `mark` notes where the listener's log ends;
`new` prints what the listener wrote since.

| | Command | What to see |
|---|---|---|
| E1 | `security cms -D -i $PROFILE -o $PWD/build/profile.plist`, then `plutil -extract Entitlements xml1 -o - $PWD/build/profile.plist`, then `plutil -extract ProvisionsAllDevices raw -o - $PWD/build/profile.plist`, then `plutil -extract ExpirationDate raw -o - $PWD/build/profile.plist` | nothing from the first; then the entitlements as XML, among them `com.apple.application-identifier` with `$TEAM.$SPIKE_ID.listener` and `com.apple.developer.team-identifier` with `$TEAM`; then `true`; then a date: write it down. **To see**: whether `keychain-access-groups` is listed, and its value (expected `$TEAM.*`): write it down. **Back to the designer** if the application identifier does not begin with `$TEAM.` |
| E2 | `codesign --force --options runtime --timestamp --identifier $SPIKE_ID.listener --sign $IDENTITY $L`, then `codesign --force --options runtime --timestamp --identifier $SPIKE_ID --sign $IDENTITY $CS` | twice the keychain's password prompt for `codesign`: **Allow**, never Always Allow; then `replacing existing signature` each time |
| E3 | `codesign --force --options runtime --timestamp --entitlements $ENT --sign $IDENTITY $APP`, then `codesign --verify --strict --verbose=2 $APP`, then `codesign --display --entitlements - $APP` | the prompt as E2 and `replacing existing signature`; then `valid on disk` and `satisfies its Designated Requirement`; then the three entitlements with `$TEAM.$SPIKE_ID.listener` and `$TEAM` in their values |
| E4 | `launchctl bootstrap gui/$(id -u) $BARE; mark; $CS old-add; $CS dp-add; new; launchctl bootout $SPIKE`, then `security find-generic-password -s xpc-spike-move` | `answered: old item added`; then `answered: failed at add: status -34018` and its text (the bare program has no access group); in the log `started as`, `passed` twice and the two answers; no output from the bootout. Then the item's attributes, among them `"svce"<blob>="xpc-spike-move"`, and no dialog. **Back to the designer** if `dp-add` answers `added`: the data protection keychain then does not need the bundle, and this draft's reason for it is wrong |
| E5 | `launchctl bootstrap gui/$(id -u) $BUNDLED; launchctl print $SPIKE; mark; $CS hello; $C hello; new` | among the lines of the print, `program = ` with `$APP/Contents/MacOS/xpc-spike-listen` and `state = not running`; `answered: hello`; `the listener closed the connection`; in the log `started as $SPIKE_ID.listener`, `passed`, `refused: requirement`. **If instead** `$CS hello` says `the listener closed the connection` or `no answer within 15 s` and the log has no `started as`: the system did not start the bundle. Write down the lines of `launchctl print $SPIKE` that name the last exit, and `log show --last 2m --style compact --predicate 'process == "amfid" OR sender == "AppleMobileFileIntegrity"'`, then the second way: `launchctl bootout $SPIKE`, `ENT=$PWD/build/xpc-spike-appid.entitlements`, step E3 again (it then shows the two entitlements of that file), then this step again. Write down which way started. **Back to the designer** if neither does: undo, then send the lines |
| E6 | `mark; $CS dp-add; $CS dp-read; $CS dp-update; $CS dp-read; new` | `answered: added`, `answered: read: first`, `answered: updated`, `answered: read: second`, and the same four in the log; no dialog. **Back to the designer** at any `failed`: undo, then send the lines |
| E7 | `$C direct`, then `$CS direct`, then `security find-generic-password -s xpc-spike-dp`, then `security delete-generic-password -s xpc-spike-dp`, then `$CS dp-read` | from each `direct`, six lines, each with a status that is not 0: `-25300` (no such item) for the read without the group and `-34018` for the five other tries, as seen on the operator's Mac on 2026-12-04; then twice `The specified item could not be found in the keychain.`; then `answered: read: second`, the item untouched. **Stop** if any line says `done` or `read:`, or the last read is not `second`: another program reached the item; undo, then send the lines |
| E8 | `codesign --force --sign - --entitlements $ENT $THIEF; $THIEF/Contents/MacOS/xpc-spike-send direct`, then `$CS dp-read` | the first prints nothing or `replacing existing signature`; then the shell prints `killed` and the program's path (the system does not start a program whose restricted entitlement no profile of its signature authorizes), or six refusing lines as in E7; then `answered: read: second`. **Stop** as in E7 if any line says `done` or `read:` |
| E9 | `codesign --force --options runtime --timestamp --entitlements $ENT --sign $IDENTITY $THIEF; $THIEF/Contents/MacOS/xpc-spike-send direct`, then `$CS dp-read` | the prompt as E2; then **to see**: `killed`, six refusing lines, or lines that say `done` or `read:`. Write down which. A program the identity signs with the holder's profile is attack 6 (the identity signs whatever is pledge or the holder), not a stop. Then `answered:` with `read: second` or, if the thief deleted or changed it, what it shows |
| E10 | `mark; $CS dp-delete; $CS dp-read; $CS move; new`, then `security delete-generic-password -s xpc-spike-move -a probe`, then `security find-generic-password -s xpc-spike-move`, then `$CS moved-check` | `answered: deleted` (or `failed at delete: status -25300`, if the thief of E9 deleted it); `answered: failed at read: status -25300` and its text; then **to see**: `answered: failed at deleting the old item: status -25244` and its text, as on 2026-12-04 (the bundled program reads the bare one's item unasked and may not delete it), or `answered: moved: ...`; no dialog. After `-25244` the `security` line deletes the old item; after `moved:` it finds none. Then `The specified item could not be found in the keychain.`; then `answered: the moved item reads back; the old one is gone; the moved one deleted`. **Back to the designer** if `move` fails otherwise (for example `-25308` at reading the old item, the keychain wanted to ask): undo, then send the lines |
| E11 | `$CS enclave`, then touch the sensor or type the login password | the system's prompt with the words `xpc spike: a key whose handle is in the data protection keychain`; then `answered: made, kept, read back, signed after the presence check, verified, deleted`. **Back to the designer** if no prompt shows or any `failed`: undo, then send the lines |
| E12 | `$CS dp-add`, then `codesign --force --options runtime --timestamp --entitlements $ENT --sign $IDENTITY $APP`, then `launchctl kill SIGTERM $SPIKE; sleep 1; $CS dp-read; $CS dp-delete` | `answered: added`; the prompt as E2 and `replacing existing signature`; then `answered: read: first` and `answered: deleted`: a new signature of the same bundle reads what the earlier one made |
| E13 | `$CS cleanup; launchctl bootout $SPIKE; sleep 1; pgrep -fl xpc-spike; security find-generic-password -s xpc-spike-move; make clean` | `answered: cleaned: 0 items deleted` (more than 0 if a step stopped early); no output from the bootout and from `pgrep`; `The specified item could not be found in the keychain.`; `build/` is gone |

**Go on** to the restructured holder when E1 to E12 show what they say (E9
and E10's move are to see either way) and the spike's steps have passed.
**Back to the designer** at every place a step says so, and at anything a
step does not name; send every line of that step to the mayor. Record
besides the lines: which entitlements file started the bundle (E5), the
profile's expiry and its `keychain-access-groups` (E1), and what E9 showed.

**What a run leaves when it stops early, and the undo.** If the bundled
listener's job is loaded (after E5), first `$CS cleanup`, which deletes
every item of the spike in both keychains. Then `launchctl bootout $SPIKE`
(no output, or `No such process` if it is gone already), `pgrep -fl
xpc-spike` (nothing; a process left is ended by `pkill -f xpc-spike`). If it
stopped before E5, or at E5 because neither way started the bundle (`$CS
cleanup` then reaches no listener), the bare listener's item may be left:
`security delete-generic-password -s xpc-spike-move -a probe`, which says it
deleted the item or that it could not be found. Then `make clean`. The App
ID and the profile stay in the account for the next run; nothing on the Mac
depends on them.

**Not part of it: the rollback.** Putting back an older copy of the
keychain is not tried here: on the operator's own account it would put back
every password of that account. If it is ever measured, then in a macOS user
account made only for it (the seal draft, Q5 a).

### The run as one script

The spike's steps 1 to 13 with the notarized step N1 to N8 between 10 and
11, and the experiment's E1 to E13, are one script, `mac/spike/run.sh`. The
operator runs it instead of typing the tables; the tables are what it does
and what it compares with. Its record is the hand check's record. It is run
from `crates/p-ledge/mac`, in one of three forms:

```text
sh spike/run.sh --commit COMMIT [--spike-id ID] [--notary-profile NAME] [--profile PATH]
sh spike/run.sh --experiment-only --commit COMMIT [--spike-id ID] [--profile PATH]
sh spike/run.sh --undo [--spike-id ID]
```

`COMMIT` is the commit the script and what it runs against were last changed
for, at least seven digits of its hash. The script accepts a `HEAD` that is
`COMMIT` or descends from it while none of the paths the run depends on
differs between the two, and `HEAD` is then the commit of the run. Those
paths are listed in the script, in one place (`DEPENDS`), from
`crates/p-ledge/mac`: `spike/` (the script, the spike's sources and property
lists), `Makefile`, `src/BuildSignature.swift` and `src/Caller.swift`. The
run reads no other path of the checkout. Otherwise it stops, naming the paths
that differ, or saying that `HEAD` does not descend from `COMMIT`.

`--experiment-only` is E1 to E13 alone, for a later visit once the profile is
made. `--undo` is the undo alone, for what an interrupted run left; it says
what it removed, asks for no commit and ends with status 1 if something is
still there. The operator sets no variable beforehand.

**Before anything** it checks, and stops with what to do if one fails: a Mac
and not root; `HEAD` accepted for `COMMIT`, as above, and the checkout clean
(`git status --porcelain` prints nothing); not over `ssh` (`SSH_CONNECTION`
set); the GUI session's domain there (`launchctl print gui/$(id -u)`); a
terminal to ask on; the tools, `swiftc` and `xcrun notarytool` among them;
the network up; and exactly one Developer ID Application identity in the
keychain, whose name gives the team, so that no team and no hash is typed.

**What it asks**, on the terminal and before any step, for each value no
argument gave:

- `SPIKE_ID`. There is no default.
- The notary profile's name (not with `--experiment-only`). There is no
  default: [`../../../doc/mvp-install.md`](../../../doc/mvp-install.md)
  section 2 leaves the name to the operator.
- The provisioning profile. It lists the files ending in `.provisionprofile`
  in `~/Downloads`, the newest first: `y` takes the newest, a full path
  another one, and an empty answer means that the experiment is not run, as
  `--profile ''` does. macOS may ask whether Terminal may access that folder.
- With a profile for the experiment, whether one is installed on the Mac,
  which no argument gives: `Is a provisioning profile installed on this Mac
  (System Settings, search "Profiles")? Type yes or no and press return:`,
  asked again on any other answer. On `yes` the script prints once `a pass
  of E5, E6, E9 and E10's read then does not show that the embedded profile
  alone does it; remove the installed copy and run --experiment-only again`,
  and goes on.

Then the profile has to be a readable file, and nothing of an earlier run may
be left: no job `$SPIKE` or `$NSPIKE`, no process whose command line holds
`/xpc-spike-listen` or `/xpc-spike-send` (not `xpc-spike`, which the
record's name and `SPIKE_ID` may hold as well), and no item of the spike that
`security find-generic-password` finds. `security` sees the file-based
keychain only; an item left in the data protection keychain shows when the
experiment's step that makes or moves it fails, and the undo after that
removes it. Something left stops the script with the `--undo` line to run.
Last, the notary profile (not with `--experiment-only`): `xcrun notarytool
history --keychain-profile NAME`, which changes nothing. While that fails,
the script shows what it said and the line that makes the profile in a
second Terminal window, with the name and the team filled in: it asks for
the Apple account's mail address and runs `xcrun notarytool
store-credentials` with `--apple-id` and `--team-id`, where `notarytool`
itself asks for the app-specific password. The script prints `Press return
to check again:` and checks again.

**The record** is one file outside the checkout,
`$HOME/procession-archives/hand-checks/xpc-spike-<UTC time>.log`, readable
by the operator alone, which `make clean` does not touch. It holds what the
terminal shows. Its head: the date and time in UTC, `git rev-parse HEAD` as
the commit of the run, the full hash of `COMMIT` (not with `--undo`),
`sw_vers`, `uname -m`, then the team, `SPIKE_ID`, the identity's hash and
name, the notary profile's name, the profile's path and SHA-256, and
`installed provisioning profile: yes (the operator's answer)` or
`installed provisioning profile: no (the operator's answer)`. Then
for each step a line `== <step>. <what it shows>`, each command as
`+ <command>` before it runs, its output and `(exit <status>)`, the
listener's log lines new since the step began (the `mark` and `new` of the
experiment, for the spike's steps as well), the step's seconds, and one
verdict: `as expected`, `to see: <what it saw>`, `Q1: a (<step>)`, or
`BACK TO THE DESIGNER: <step>, <what differed>`, a Stop of a table included.
The two builds are steps of their own, `make-spike` and `make-experiment`.
The text of `notary-log.json` and of `profile.plist` goes into the same
file, each under a line that names it (`profile.plist` into the file only).
The last line the script prints is the file's path.

It judges by the markers the tables name: the sender's `answered:` line and
its other words, the new log lines, the exit statuses, `codesign`'s words and
the CDHash values. Whatever a step does not name is `BACK TO THE DESIGNER`.
In E7, other statuses than the expected ones, none of them 0, are `to see`.
It cannot see a dialog or read a system prompt's words, so "no dialog" and
the words of steps 9 and E11 are the operator's to report; the closing lines
say so.

**At a `BACK TO THE DESIGNER`, any other stop and an interrupt** (Ctrl-C too)
it runs the undo: `$CS cleanup` if the bundled listener's job is loaded, the
bootout of `$SPIKE` and of `$NSPIKE`, an end for a process left, `security
delete-generic-password` for `xpc-spike-move` and `xpc-spike` with the
account `probe`, the whole of `build/spike.log` into the record, and `make
clean`; it lists what it removed, and says so if the network may still be
off. Then the closing lines, `NOT DONE: <the steps not run>` (an interrupted
step among them), the record's path, and status 1. A `Q1: a` ends the
notarized step only: those of N3 to N7 not run yet are written `not run (Q1:
a)`, N8 runs, and the run goes on with step 11.

**The closing lines**: `== result`, the commit of the run (`HEAD`) and the
commit named, one line per step with its verdict; after a step 5 that showed
nothing, a line that says so; `Q1: c with notarized` or `Q1: a` by the table
of Q1 (`Q1: not decided` after a stop before it was,
`Q1: not run (--experiment-only)`); `experiment: go on`,
`experiment: back to the designer` or `experiment: not run (no profile)`
(after another stop, `not run (the run stopped before it)` or
`not finished`); that a dialog or prompt the script did not announce is not
in the record and is to be said with it; and the record's path. A run that
reached its end ends with status 0. Arguments it does not take, no Mac, or
root end it with status 2 and no record.

**What it cannot do alone**, and so says and waits for:

- **The keychain's prompt** before `codesign` uses the identity's key:
  sixteen times in a whole run (spike 1, 6, 7, 8; N1, N6; E2, E3, E9, E12),
  once more if E5 takes the second way. Before each it prints `the keychain
  asks for its password for codesign now: Allow, never Always Allow`;
  `codesign` waits for the answer.
- **The touch** for steps 9 and E11: it prints `touch the sensor or type the
  login password now; the prompt closes after 45 s` before it sends.
- **The network** for N4 and N7: it prints `turn the network off now (Wi-Fi
  off in Control Centre, any cable out), then press return`, reads the
  return from the terminal, and checks with `$ON`; while the network still
  answers it asks again, and after the third time it stops. Back on, before
  N5 and after N7: `turn the network on again (Wi-Fi on, the cable back),
  then press return`, and it waits up to 60 seconds for `$ON` to print
  nothing.
- **The account's steps** (App ID and profile) are made beforehand in a
  browser; the script takes the profile's path.

It never answers a prompt, prints a secret, passes or reads a password, or
touches a keychain item that is not the spike's. Step 5's sender is the one
job it puts in the background; it waits for it at most 30 seconds, then ends
it and stops.

## Consequences

### Of what is landed, what is kept and what goes

pledge's side (procession `f14ad51`):

- **Kept**: the listening socket that no path leads to, pledge's check of
  the listener by its process id, the reset taken as pledge's end, and their
  tests. It stays the transport for a holder pledge starts as its child: the
  holder in files and the fake.
- **Goes**: nothing. On a Mac with `key_holder_service`, pledge no longer
  starts a holder; the code path for XPC is added beside it. pledge does not
  touch the keychain, so the bundle and the data protection keychain change
  nothing of it.

The holder's side (procession `3ea5b9f` and the keychain as built):

- **Kept**: `CALLER_ID` and `make program`'s refusal without it, the team
  and identifier in `SigningTeam.swift`, the requirement's text (now handed
  to XPC instead of checked by the holder), the holder's check of its own
  signature (with the entitlements it now requires), the tags, the Secure
  Enclave signer, the fake's socket entry and the tests of the protocol over
  it.
- **Goes from the real holder**: the socket as its standard input
  (`mac/src/Entry.swift` stays for the fake only), the reading of the
  caller through `LOCAL_PEERTOKEN` (`mac/src/real/CallerSignature.swift`),
  its judgement (`mac/src/Caller.swift`) and their tests
  (`mac/tests/CallerTests.swift`), the fake's stand-in for them
  (`mac/src/fake/FakeCaller.swift`), and the test tool's
  `--exec-after-connect`.
- **Changes in the real holder**: `mac/src/real/LoginKeychain.swift` keeps
  its items in the data protection keychain under the group, with no access
  list; the file-based keychain is not opened (QM a).

### The pieces to build, in order

Each is one piece of work for the mayor to turn into a bead; each waits on
the one before it unless it says otherwise.

1. **The spike** (`mac/spike/`, `make spike`), as above. Built: procession
   `d5c1962`.
2. **The operator runs the spike** with its notarized step, by
   `spike/run.sh`, and the script's record is the record. If step 5 says
   `passed`, or 9 or 10 fail, nothing below is built: the designer reads the
   lines first. The record's `Q1:` line says which of a and c with notarized
   pieces 5 and 8 build. Waits on 3 and 3a. Run on 2026-12-04 (procession
   `1e21c35`): step 5 refused, 9 and 10 as expected, `Q1: a`.
3. **The experiment's additions to the spike**, as "What a builder builds for
   it" says. Swift and the Makefile. Built in `mac/spike/`; not compiled or
   run.
3a. **The notarized step's additions and the script**, as "What a builder
   changes in the spike for it" and "The run as one script" say. Built in
   `mac/spike/`, the script as `run.sh`; not compiled or run on a Mac.
4. **The operator makes the App ID and the profile, and runs the
   experiment**, and records it. Can be the same visit as 2. If a step sends
   it back, nothing of 5 is built until the designer has read the lines.
   Run on 2026-12-04, the second time with the embedded profile alone
   (procession `86fcd04`): `experiment: go on`.
5. **The restructured holder** (`crates/p-ledge/mac`), one piece: the
   argument, the Mach service, the requirement on each connection, one frame
   per message, one call pending in the process, the uid check, the end with
   the last connection, the diagnosis lines and the log; the bundle with
   `Info.plist`, the profile copied in from `PROFILE` and the entitlements
   file, from `make program TEAM_ID=... CALLER_ID=... PROFILE=...` (which
   refuses without `PROFILE`); the check of its own signature with the three
   entitlements; every item in the data protection keychain under the group;
   no move of an earlier build's items (QM a); `make agent` and the property list naming
   the program in the bundle, `make drive` with `TEAM_ID` and `HOLDER_ID`,
   the tool's `--exec-after-send` and `wait`; what goes above, the spike
   removed; `holder-for-a-mac.md` with the hand test above in place of "Who
   the holder answers", the bundle's signing in its steps 3, 5 and 8, its
   sections "Another program" and "A planted key" for the group (another
   program is now refused the delete and the plant), and a section for a Mac
   whose earlier build made keys: its undo's steps 42 and 43, run until 42
   finds nothing, and a new setup.
   Under Q1 c with notarized, `and notarized` in the requirement. Waits on
   2 and 4.
6. **pledge under c** (`crates/p-ledge`): `key_holder_service`, the libxpc
   module, pledge's own team, the requirement on the holder, the start as a
   connection, the end, the words for a missing service;
   [`../SPEC.md`](../SPEC.md) section 8 and
   [`../doc/holder-protocol.md`](../doc/holder-protocol.md) section 2. Waits
   on 2 only: pledge touches neither the bundle nor the keychain. Can be
   built beside 5; type-checked only in the guest.
7. **The first approval on a Mac** ([`../doc/first-approval-on-a-mac.md`](../doc/first-approval-on-a-mac.md))
   with `key_holder_service`: its setup bootstraps the two agents from
   `mac/build/` and boots them out at its end; the holder identifier is the
   one fixed for hand checks, with its profile. With 5 and 6.
8. **The operator's hand test**: the first signed run with the section
   above, then the first approval on a Mac, on the commit that lands 5 to 7;
   under Q1 c with notarized, with the tool and pledge notarized first.
   Beforehand, in the account, the App ID and the Developer ID profile for
   `$CALLER_ID.holder`, as steps 2 and 3 of the experiment's account steps
   with that bundle identifier and the name `pledge holder hand checks`.
9. **The package's part** (L8, with the package for persons): the bundle at
   its root-owned place, signed with the entitlements and the release
   profile embedded; the release identifier's App ID and profile, made by
   the operator; the signing step (`ci/package/sign-mac.sh`) takes the
   profile's path and refuses a holder bundle whose entitlements or profile
   are not the release's; the two property lists in `/Library/LaunchAgents/`
   naming the program in the bundle, their bootstrap and removal;
   `key_holder_service` in the person's `config.json`. The signing step's
   refusal of a pledge without the hardened runtime is built already (its
   step 4), and under either answer to Q1 it stays. The
   profile's expiry (experiment E1) bounds how long a release's holder can
   be signed again with it; what happens to an installed holder when its
   profile has expired is not known (below).

### What the pages say when it is built

- **`holder-protocol.md` section 2**: two transports for the same bytes, the
  socket to a child (the holder in files, the fake) and XPC to the Mac
  holder's service, one frame per message; the Mac holder serves only
  messages XPC let through against pledge's requirement. Sections 3 to 9
  stay version 1.
- **`holder-for-a-mac.md`**: the holder as a launch agent in its bundle,
  the argument, the property list, the profile, the entitlements, no move
  and the lines that remove an earlier build's items, a new release's
  profile when the certificate is renewed,
  the build's values, the hand test above.
- **`keys-on-a-mac.md`**: section 1 and 2, the items in the data protection
  keychain under the holder's access group, no access list; section 3.3,
  "only the key holder can read the handle, and it acts only on connections
  whose messages XPC checked against pledge's requirement by the token they
  were sent with"; attack 15, the delete and the plant refused to another
  program by the group (with the experiment's E7 and E8 as what shows it),
  what is left being attack 6; attack 16 names XPC as what stands, and under
  Q1 a the limit of step H, under Q1 c with notarized the ticket as what
  binds the hardened runtime and, if N4 refused, the network a new pledge
  needs once; attack 6 gains the holder's profile (below).
- **`../SPEC.md` section 8**: `key_holder_service`, the bundle, the check
  built, and shown once step 8 is recorded.
- **`../../../doc/approvals.md` section 4** is checked against
  `keys-on-a-mac.md` once that page is changed; nothing in it is known to
  need a change.

### What waits on it

The operator's hand test of part 9 and the second hand check of
[`city-mail-as-a-procession-service`](../../../doc/adr/city-mail-as-a-procession-service.md)
(its roll-out step 9), that draft's acceptance, any raised automatic
ceiling, and the seal of
[`pledge-state-files-against-a-file-alone-widens-nothing`](pledge-state-files-against-a-file-alone-widens-nothing.md),
which travels as one more pair of operations over this transport and keeps
the latest seal in the holder's group. Until step 8 is recorded, no automatic ceiling is raised on the strength of the
holder's check, and the socket build's check is described as it is: built,
not shown, and expected not to hold against `exec`.

What this decision leaves open, on purpose, as the accepted ADR did: a fault
in pledge itself gets every key (attack 4 of `keys-on-a-mac.md`); the
developer identity signs whatever is pledge (attack 6); no program but
pledge uses a key directly. New with c: a program of the account can boot
the agents out of its own session, so that pledge does not start; it can
end pledge anyway, and gains no signature.

New with the bundle and its profile:

- **The identity reaches the group.** A program that the team's identity
  signs with the holder's identifier, its entitlements and the holder's
  profile (which lies readable in every installed bundle) is the holder to
  the keychain: it reads every handle and the secret. That is attack 6 as it
  stands, the identity signing whatever is the holder, not a new way in; a
  copy signed ad hoc or by another team is refused (experiment E8). A
  program the identity signs under another identifier with the holder's
  profile and entitlements reaches the group as well (E9, on the operator's
  Mac): the identifier is no bar, the identity is. As read from E1 and not
  shown: since the profile authorizes the team wildcard, any Developer ID
  profile of the team with that wildcard authorizes the holder's group, so
  the program need not carry the holder's application identifier either.
  Either way it is a program the identity signed, as for pledge's own
  requirement; while the identity signs other products as well, their builds
  are among what it signs. The bar is the identity key's access list, which
  the owner keeps ("The identity's key and `codesign`"); on the operator's
  Mac on 2026-12-04 `codesign` signed E9's thief without the keychain
  asking.
- **The developer account** makes the profiles. Whoever can make a
  Developer ID profile for the holder's App ID in the team's account still
  needs the identity's private key to sign with it; the account alone
  signs nothing.
- **An expired profile.** What an installed holder does once its profile has
  expired is not known: if the system then refuses to start it, pledge on
  that Mac stops until a new release with a new profile is installed. The
  experiment records the expiry; nothing here measures what happens after
  it. The same is not known of a holder whose signing certificate has
  expired; the profile names that certificate (account step 3), so a release
  after a renewed certificate carries a new profile ("A new build of the
  holder").

### Not verified

Shown on the operator's Mac on 2026-12-04 (macOS 27.2.1), as "What the
operator's Mac showed" says: spike steps 1 to 13, the notarized step to N5
(N6 and N7 not run, and not needed: Q1 is a by N5), and the experiment E1 to
E13, E1 to E10 first with the profile installed as well as embedded
(procession `1e21c35`), then all of E1 to E13 with the embedded profile
alone (`86fcd04`, `HEAD` `46cd953`). The operator saw no dialog that the
script did not announce; the keychain's prompt for `codesign` did not come
in the second run, for a cause not shown. Where a point below is one of
those, the runs settle it as that section says. Still not known: the cause
of E10's -25244 (with no move it decides nothing); why `codesign` was not
asked (the identity key's access list, which nobody has looked at); whether
E12's new signature changed the CDHash (read: a signature of the same bytes
with the same entitlements keeps it, so other code reaching the item rests
on E9). That XPC's check makes no online lookup is read from N5's 0.01 s,
not traced; whether it passes a sender whose ticket the Mac holds is not
shown.

Before that run nothing here was run, and no Mac was used. Every statement about XPC,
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
  and that it has no term for the hardened runtime (step 7); `csreq`'s
  refusal of `runtime` and its compiling of `notarized` were seen on the
  operator's Mac, macOS 27.2, on 2026-12-03;
- everything the notarized step shows (N1 to N7): that libxpc takes
  `notarized` in a peer requirement and evaluates it against the running
  sender; that a ticket names a cdhash and the cdhash covers the hardened
  runtime's flag (N6); whether the Mac keeps a checked ticket without the
  network (N7) or takes one it never checked (N4); how long a submission
  takes (N3); that a ticket made from a package's submission does for the
  installed pledge what one from a ZIP archive does for the bare sender (not
  shown by any step; the package's hand test shows it); the exact progress
  lines of `notarytool` and the form of its log's `ticketContents`, as the
  designer knows them. What Apple's pages say of notarization was read from
  the guest on 2026-12-03, in the evening, once `developer.apple.com`
  resolved again: "Customizing the notarization workflow" and "Resolving
  common notarization issues"; TN3127 on code signing requirements was read
  as well and says nothing of `notarized`;
- that a launch agent of the GUI session can ask for user presence and use
  the file-based login keychain with an access list naming it, as the holder
  does as a child of pledge today (steps 9 and 10);
- everything the experiment shows (E1 to E12): that a bundle with a
  Developer ID profile and these entitlements starts as a launch agent and
  is in its access group there; that the data protection keychain then
  gives the holder add, read, change and delete of its own item and no other
  program any of them; that the bare program's file-based item is read
  unasked by the bundled one of the same team and identifier; that a Secure
  Enclave handle kept in the group signs after the prompt; that a new
  signature of the bundle keeps its items; what a Developer ID profile
  authorizes and until when. Apple's pages could not be reached from the
  guest on 2026-12-03 (the name `developer.apple.com` did not resolve), so
  none of this was read for this draft; the statements from TN3137 are those
  the seal draft quotes, read there on 2026-12-03;
- the account's pages and their names (the experiment's account steps), as
  the designer knows them;
- `spike/run.sh` on a Mac: it was syntax-checked and its flow tried in the
  guest against stand-ins that repeat what the tables say, which shows
  nothing of macOS. In particular the forms of the output it reads
  (`launchctl print`, whose man page says its output is no interface,
  `codesign`, `notarytool`, its log's `ticketContents`, `security`);
- what an installed holder does after its profile expired;
- of "A new build of the holder", everything the table marks as reading:
  that a renewed profile, a new certificate with a profile made for it, or
  development signing do what the table says, and that a query with other
  attributes does not find an item; that a profile is bound to the
  certificate it was made for as the account step says;
- that `xpc_connection_get_euid` gives the sender's effective uid, and that
  a session reached over `ssh` does not reach the GUI session's service;
- that `launchctl bootstrap` takes a property list from `mac/build/`, that
  `launchctl kill SIGSTOP` stops the job's process, and that
  `ThrottleInterval` 1 restarts a quickly ended holder at once;
- that `xpc_connection_send_barrier` runs only after the message is with the
  kernel;
- the cost of the pieces, which is the designer's estimate, not measured.
