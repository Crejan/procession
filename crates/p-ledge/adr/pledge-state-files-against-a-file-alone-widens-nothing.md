---
id: pledge-state-files-against-a-file-alone-widens-nothing
title: The key holder seals every state file pledge reads, and what the person decides is signed with their key as well
date: 2026-12-03
status: proposed
---

# The key holder seals every state file pledge reads, and what the person decides is signed with their key as well

## Context

The operator decided on 2026-12-03 that what pledge lets through is covered
by a signature with the person's key, and that a file alone widens nothing
([`a-delegations-grant-is-fixed-in-its-certificate`](../../../doc/adr/a-delegations-grant-is-fixed-in-its-certificate.md),
section "The principle"), for every state file of pledge. An earlier text of
this draft checked each file against that and asked four questions: what
covers a program's general admission (Q1), whether a lost narrowing departs
from the principle (Q2), what covers the site's anchors (Q3), and what stands
against a planted key by `own-keys.json` and the record (Q4).

The operator answered on 2026-12-03, in their words:

> Q1: b, an admission is signed with my key under a presence check. Q1 to Q3
> together, as a direction for the designer: the key holder provides a seal
> over every state file pledge reads.
>
> 1. The holder keeps a seal key that does not ask, and only pledge may use
>    it; pledge has every write of its state sealed by it.
> 2. The holder keeps the latest seal itself, outside the state directory of
>    pledge, so that a file put back from an older state is seen as well as a
>    changed or deleted one. Check which form of the keychain lets no other
>    program read, replace or delete that entry unnoticed; a deleted seal
>    where keys exist stops pledge.
> 3. What I decide (admitting or blocking a program, the anchors at setup) is
>    in addition signed by my key under a presence check, as Q1 b.
> 4. A seal that does not match: pledge names the file and does not go on
>    until I clear it with a presence check or set pledge up again.
> 5. It rests on the check that only pledge talks to the holder, so it comes
>    after the exec finding is settled. Linux keeps keys in files and stays
>    unprotected, as today.
>
> Name what is left (a rollback the holder cannot see, if any). The draft
> comes back to me with questions.

> Q4: b, the one-time rebuild of own-keys.json from the record goes. No
> installation of the builds of 2026-12-01 has keys that must stay.

An earlier text of this draft worked the direction out and asked five
questions ("The questions", below). The operator answered them on
2026-12-03, 22:00 UTC, verbatim:

> Q1: a, the holder seals with its own secret; no new key.
> Q2: b, the data protection keychain, as Apple intends it: the holder moves
> into an app-like bundle with a Developer ID provisioning profile, and this
> is done together with the move to XPC (my choice c on the exec finding), one
> restructuring of the holder, not two. The experiment on my Mac comes first;
> the steps for it, complete, from the designer.
> Q3: a, a block is sealed, not signed; an admission and the lifting of a
> block are signed.
> Q4: b, a file that does not match is set aside under a presence check and
> kept for inspection; config.json and own-keys.json only through a new setup.
> Q5: a, named in keys-on-a-mac.md, not closed.

This text is the design with those answers. The restructuring of the holder
that Q2 b asks for, together with XPC, is
[`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md)
(proposed), with the experiment on the operator's Mac that comes first. Q4 b
of the earlier text is built (procession `6068ee3`); below it changes only
what the record is read for.

The measure stays the earlier one: what somebody who can write a state file
can make pledge sign, sign without asking, or put to the person, that no
signature with the person's key covers. A program of the person's account
can write the state directory (mode 0700, the person's own:
[`keys-on-a-mac.md`](../doc/keys-on-a-mac.md) section 2) and can end pledge,
so a file it writes counts from pledge's next start.

### The seal

**What it is.** A seal is the key holder's statement of each state file's
content as pledge last wrote it: per file its name and the SHA-256 of its
bytes (for the record, its last entry; below), and one counter over all of
them that rises with each write. The holder keeps the latest seal in one
item of the data protection keychain under the holder's access group
(Q2 b), outside pledge's directory, and nowhere else; pledge keeps no seal
file of its own. Holding the latest seal itself is what makes a file
put back from an older state show: its digest is not the one the holder
keeps.

**The seal key** (Q1 a, decided). The operator's point 1 asks for a seal key that does not
ask. The holder already has one: its own secret (32 random bytes, in a
keychain item only the holder can read; `keys-on-a-mac.md` section 2 and
attack 15), with which it tags every item it makes. The item that keeps the
latest seal is tagged with it like every other item, under a label of its
own, so that a tag for a key's item is never a seal. In the holder's group
no other program can put an item in its place; one that the identity signed
as the holder could (attack 6), and its item carries no good tag unless it
also read the secret, which it then can. There is no separate seal key: it
would add nothing that the item's tag does not already give, and it would be
the fifth key that the accepted
[`presence-for-acts-without-a-signature`](presence-for-acts-without-a-signature.md)
refused ("No fifth key").

**How a write goes.** pledge writes a state file atomically today (a
temporary file, then a rename: `src/own_keys.rs` `write`,
`src/delegations.rs` `save`, `src/answers.rs` `write`). With the seal:

1. pledge sends the holder the file's name and the digest of the bytes it is
   about to write: "next". The holder keeps it in the item beside the
   current digest and answers.
2. pledge writes and renames as today.
3. pledge sends "done". The holder makes the next digest the current one and
   raises the counter.

At start pledge asks the holder for the latest seal and compares each file.
A file that matches the current digest, or the next one where pledge went
down between 2 and 3, is good; the next one then becomes current. This keeps
a crash from looking like a written file.

**At start, and what stops pledge** (point 4 and point 2's last sentence):

- a file whose digest is neither: pledge names the file, records
  `state-not-sealed` with the file's name and digest, and does not go on;
- a file the seal names that is gone, or a file the seal does not name that
  is there: the same;
- no seal item while the holder lists keys of pledge's own: the same, for
  every file. No seal item and no keys is a new state, and the first write
  makes the first seal.

How the person clears a mismatch is Q4 b ("Clearing a mismatch", below).

**Only pledge.** Sealing and reading the seal are holder operations, so the
seal is worth exactly what the check "only pledge talks to the holder" is
worth (point 5; "The seal under the answer to the exec finding", below).

### The files and what the seal covers

Read on `agent/main` at `df130f1`: every file pledge opens in its state
directory is opened in `Shared::new` (`src/shared.rs` lines 218 to 240), in
`load_programs` (same file, line 540) and by the setup (`src/setup.rs`), and
named in `src/paths.rs`. Not run.

| File | What it holds | What the seal covers | What is signed with the person's key in addition (point 3) |
|---|---|---|---|
| `config.json` | the person, the site, the broker's address and the anchors `tls_root`, `site_ca`, `ssh_ca`, `hosts` with their keys, `services` with URLs, `key_holder`, `dialog`, limits (`src/config.rs`) | every byte | the anchors, at setup: `broker` (address, `tls_root`, `site_ca`, `ssh_ca`) and `hosts`, by the delegation key under a presence check, checked at each start. `key_holder` and `dialog` are fixed in the Mac package's build ([`mac-holder-answers-only-an-allowed-caller`](mac-holder-answers-only-an-allowed-caller.md)) |
| `services.json` | the service entries pledge verified against `broker.ssh_ca`, as verified values with the narrowable places among them, and what they were verified for (`SPEC.md` section 4, "The store") | every byte, the places and each entry's `at` included | nothing: an entry is the service's statement, signed by its key; see "The narrowing's placement beside the seal" |
| `delegations.json` | each delegation: its grant, `withdrawn`, `last_asked`, `other_service_refused` | every byte | the grant is covered already, by the digest in the agent's certificate (the principle's ADR); the seal adds a withdrawal, the notes and a deleted entry, which the digest does not cover (`keys-on-a-mac.md` attack 17) |
| `answers.jsonl` | `used` and `answer` lines (`src/answers.rs`, module text) | every byte after each append and after the compaction at open | nothing: an `approved` answer is of use to a service only if the person's key signed exactly its request (`crates/p-act/src/sign.rs`, `verify_approval`) |
| `programs.json` | per program `admitted` or `blocked` (`src/shared.rs`, `load_programs`) | every byte | each admission and each lift of a block, by the delegation key under a presence check (Q1 b of the earlier text); a block is sealed, not signed (Q3 a) |
| `own-keys.json` | the public half, purpose and protection of each key pledge made (`SPEC.md` section 2) | every byte | nothing new: each key is the person's own and the site certifies the lower ones |
| `broker-state.json` | restrictions, certificates (verified again when loaded), the person's groups (shown, never trusted) (`src/broker_state.rs`, module text) | every byte | nothing: what it keeps narrows or is verified again |
| `record.jsonl` | what pledge did, as a hash chain ([`record-is-a-chain-of-raw-lines`](record-is-a-chain-of-raw-lines.md)) | its last entry's `seq` and hash, after each append; after a trim, also the first entry. The chain holds what lies before the last entry: a record rewritten from an earlier point no longer ends in the sealed entry | nothing |

With Q4 b built, pledge reads the record at start only for the requests it
was holding when it went down (`src/shared.rs`, `settle_lost`).

**Not sealed:**

- `keys/`, where the holder in files keeps its keys (`src/serve.rs`
  line 95): whoever can write it can read the keys, so a seal adds nothing
  (Linux, below).
- The person's `known_hosts` files outside the state directory
  (`src/serve.rs`, `default_known_hosts`): they are the SSH client's and the
  person's, written by `ssh`. pledge takes from them a name to show and
  whether a host key is verified; a bound key is fixed by the host key's
  fingerprint, never by a name (`SPEC.md` section 2, "A bound key"). Not
  checked further here.
- What pledge is given on its command line (`--service`, `--tls-root`):
  the person's own, not a file.

**What changes against the earlier check.** The earlier table found three
files that did not hold against a writer alone: `programs.json` (any
admission), `services.json` (the places) and a lost narrowing in any file.
With the seal built on a closed exec finding, a write to any of them, a
deleted line or a deleted file stops pledge; with point 3 an admission a
writer adds is unknown even after a mismatch is cleared. `config.json` and
`services.json` no longer need a service of the writer's own to be read as
harmless: a written anchor stops pledge, and the anchors are signed besides.

### The keychain entry that keeps the latest seal

The operator asked which form of the keychain lets no other program read,
replace or delete that entry unnoticed. Apple's documentation (read on
2026-12-03; quoted from the pages named) and what was seen on a Mac:

**What Apple states.**

- macOS has two keychain implementations, the file-based keychain and the
  data protection keychain, with different access control: "The file-based
  keychain uses access control lists (`SecAccess`). The data protection
  keychain uses keychain access groups, supplemented by an optional access
  control object" (TN3137, "On Mac keychain APIs and implementations").
- In the data protection keychain, "For an app to access a keychain item,
  one of the groups to which the app belongs must be the item's group", an
  item without an explicit group "is only accessible to the app creating the
  item, since no other app can be in that group", and `SecItemUpdate`,
  `SecItemDelete` and `SecItemCopyMatching` "search all the app's access
  groups" (`kSecAttrAccessGroup`). So by Apple's text another program can
  neither read, nor change, nor delete such an item.
- The access groups come from entitlements that "must be authorized by a
  provisioning profile. Your program needs an app-like bundle structure in
  which to embed that profile. This is standard for app and app extensions
  but not for command-line tools" (TN3137). It is available only in a user
  login context.
- File-based keychains "are stored, as the name suggests, in files"; the
  per-user login keychain is `~/Library/Keychains/login.keychain-db`. From
  macOS 26.4 a keychain file "might reference a protected entropy file" in
  `/var/db/SystemKeys`, which "is not directly accessible, even when running
  as root" (TN3137, "Backing up a file-based keychain").
- Not stated on any page read: whether an access list governs deleting an
  item; where the data protection keychain lies on disk, whether a program
  of the account can replace it, or any protection against an older copy;
  any counter that rises and cannot be set back.

**What was seen on a Mac.** pledge keeps its items in the file-based login
keychain with an access list (way A of
[`mac-key-handles-in-the-keychain`](mac-key-handles-in-the-keychain.md)). The
list keeps another program from reading an item, not from deleting it or
adding its own, without a prompt (`keys-on-a-mac.md` attack 15, seen
2026-12-01). The data protection keychain (way B) was refused for a plain
program with -34018 (`mac-key-handles-in-the-keychain`, Context).

**What that gives the seal's item:**

| Act of another program | File-based login keychain, the item tagged (way A, as built) | Data protection keychain under pledge's group (way B) |
|---|---|---|
| read it | refused by the access list (K2, K4); the seal is no secret anyway | refused by Apple's text |
| change or replace it | it can delete the item and add one of its own; the new one has no good tag, and pledge stops: seen | refused by Apple's text |
| delete it | it can, without a prompt: pledge stops where keys exist (point 2). Seen, not unnoticed; a denial of pledge, not a widening | refused by Apple's text |
| put back an older copy of the item alone | it cannot make the older item again (it cannot read it to copy it); a copy of the whole keychain file is the next row | not stated |
| put back an older copy of the whole keychain file, with pledge's directory | expected to be possible: both are files of the account. The holder then sees an older state that matches its older seal. Not seen; whether a running `securityd` takes a file put back, and whether a file of macOS 26.4 opens with its protected entropy file, is not measured (below) | not stated where the store lies or whether it can be put back |

So the form that lets no other program read, replace or delete the entry is,
by Apple's text, the data protection keychain. **Decided (Q2 b): the latest
seal lives there**, in the holder's access group, as every other item of the
holder once it is restructured
([`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md),
"The data protection keychain"). There is no file-based seal before it: the
seal is built on the restructured holder only.

What that does to attack 15 of [`keys-on-a-mac.md`](../doc/keys-on-a-mac.md)
(the earlier text's "gap 15"), for the seal and for every key:

- **a delete** by another program is refused, so a deleted seal where keys
  exist is no longer something any program of the account can cause; pledge
  still stops on it (point 2), for the case that does remain (a program the
  identity signed as the holder, attack 6);
- **a plant**, of a seal, a key or a secret of the holder's own, is refused
  by the group; the tag stays as a second line;
- **what stays open** is attack 6 (the identity signs a program as the
  holder, with the holder's profile, and that program is in the group) and
  the rollback below, which Apple's text does not speak to for either
  keychain.

That the group refuses another program is what the experiment of that
draft shows on the operator's Mac (its steps E6 to E8) before anything of
this is built.

**The hand check** (the operator's, on a Mac, on the build that lands the
seal; nothing of it was run). Named here, written out with every option and
what each step prints when that build lands:

1. Another program (the unsigned test tool) tries to read, change and
   delete the seal's item, and to add one under its label in the holder's
   group, while pledge is stopped: each is refused; pledge, started, goes on
   as before.
2. A state file is changed by hand while pledge is stopped (a line added to
   `programs.json`); pledge, started, names that file, records
   `state-not-sealed` and does not go on; clearing it (Q4 b, below) sets it
   aside and pledge goes on without it.

A deleted seal where keys exist is shown by the tests against the fake
holder, not on a Mac: no program but the holder can delete it there.

**The rollback is not measured on the operator's account.** Putting back an
older copy of the keychain would put back every password of that account.
If it is ever measured, then in a macOS user account made only for it; Q5 a
names it either way.

### Clearing a mismatch (Q4 b)

A file whose digest the seal does not hold is set aside, never taken:

- `pledge serve` names every file that does not match and does not go on.
  The person clears with `pledge state clear` (no argument), which shows the
  files' names and asks for presence through the holder, with the words
  `set aside the state files that pledge did not write`.
- After the presence check, each such file is renamed in pledge's directory
  to its name followed by `.set-aside-` and the time in UTC, kept there for
  a look, and never read by pledge again. The record gets `state-set-aside`
  with each file's name, its digest and its new name.
- pledge then goes on without the file: without `answers.jsonl`,
  `programs.json`, `broker-state.json` or `services.json` it starts as with
  a new one (it asks again, and takes the entries and restrictions the
  broker carries at the next sign-in); without `delegations.json` the
  requests of running agents are refused until they are started again (not
  verified); a record that does not match is set aside and a new chain
  starts with an entry naming the old one's last hash.
- `config.json` and `own-keys.json` are not cleared this way: pledge says
  that they need a new setup, and `pledge setup` again is the only way on.
  A new setup sets aside every file and starts a new seal.
- The holder seals what pledge then writes as for any write.

The command's name and the words are this draft's; `../SPEC.md` section 7
takes them when piece 12 below is built.

### The seal under the answer to the exec finding

The operator answered the exec finding on 2026-12-03 with c: XPC with a code
signing requirement on the peer, the holder a `launchd` service
([`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md),
proposed in that form, now together with the bundle, the profile and the
data protection keychain of Q2 b). The seal is one more pair of holder
operations, so:

- **What the seal is worth.** It stops every program but pledge: the holder
  acts on "next", "done" and "read the seal" only in a message that XPC let
  through against pledge's requirement, checked by the token the kernel
  stamped on that message when it was sent, as for `sign`. Left: a fault in
  pledge itself, the rollback, and what that draft's Q1 leaves of pledge's
  hardened runtime. This holds once that draft's spike, step 5, its
  experiment and its hand test have shown it.
- **How a seal request travels.** As every request of the holder protocol
  under c: one frame per XPC message on pledge's connection to the holder's
  service, the answer on the same connection. pledge sets the holder's
  requirement on that connection, so a service of the same name that another
  program put into the person's session is never taken for the holder, and
  the seal pledge reads at its start is the holder's.

Under a, which the operator did not choose, building the seal would have met
the principle as its words go ("a file alone") and stopped nothing more;
that is why point 5 puts the seal after the exec finding.

### The narrowing's placement beside the seal

The piece cut earlier: a narrowed name is placed only by a service entry
pledge verified since it started; places read from `services.json` are not
used until the broker carries the entry again. Is it still needed beside the
seal?

It is built (procession `9fa1582`). What it does beside the seal:

- **On a Mac, once the seal stands on the restructured holder: no longer for
  a written file,** since a written `services.json` stops pledge. It still
  stands where the seal does not see: an older genuine entry put back with
  the whole keychain (the rollback below) is not used until the broker
  carries the current one. It costs one verification per entry with places
  per start.
- **On Linux: it gains nothing.** The holder in files keeps the keys in
  `keys/` of the same directory (`src/paths.rs` line 57), so whoever can
  write `services.json` can read the key for automatic approvals and sign
  without pledge. The code is the same on both, so it costs nothing to have
  it there.

### What is left

With the seal built on the restructured holder, and point 3:

1. **A rollback the holder cannot see** (Q5 a: named in `keys-on-a-mac.md`,
   not closed). A program of the account that has kept a copy of the
   keychain's store and of pledge's directory puts both back. Where the data
   protection keychain's store lies, and whether a program of the account
   can copy it and put it back so that the system uses it, Apple's text read
   does not state, and nothing here measures it. If it can, the holder's
   latest seal is then the older one, and the files match it. pledge runs
   with that older state. What it brings back: an admission the person
   later turned into a block (the admission still carries the person's
   signature), an older anchor the person signed at an earlier setup, an
   older `services.json` (the narrowing's piece keeps its places from use),
   `used` lines and restrictions that came later are gone (a service's own
   store and the broker still refuse), a delegation withdrawn later (its
   certificate ends within 24 h; the broker holds a withdrawal it has
   stored). It also brings back the handles of keys retired after the copy,
   which `keys-on-a-mac.md` already says ("Deleting is not blocking").
   Everything that comes back is a state pledge itself once wrote: what the
   person decided earlier and changed later, and what was signed then. What
   would close it: a counter outside the account, such as the broker keeping
   the latest seal counter of each person and refusing a sign-in with an
   older one (Q5 b, not chosen).
2. **The developer identity** (`keys-on-a-mac.md` attack 6): a program the
   identity signs as the holder, with the holder's profile, is in the
   holder's group, reads the secret, and can write a seal and items that
   pass. The planting of attack 15 by any other program is closed by the
   group (above).
3. **A fault in pledge itself** (`keys-on-a-mac.md` attack 4), as today.
4. **Linux.** Keys in files, no seal, as today: whoever can write the state
   directory can read the keys and sign without pledge. pledge says so when
   it starts (`SPEC.md` section 8). Nothing of this draft is built for the
   holder in files; pledge without a holder that seals runs as now.
5. **Until the restructured holder and the seal are built**, everything the
   earlier text found stays: an admission written into `programs.json`, a
   lost narrowing, and the anchors without the person's signature. This is
   the state of what is built, not a state designed to last.

### The questions

The operator decided the direction; these are what it leaves open.

#### Q1. The seal key

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **The holder's own secret**, under a label of its own: the seal's item is tagged with it like every item | the item, its label, the two operations | read, replacement and deletion as the table above; no new key, "No fifth key" stands | what that table leaves open |
| b. **A key of its own that does not ask**, made in the Secure Enclave: the holder signs the seal with it | a key, its handle in an item tagged like the others, a signature per write (its time not measured), and a correction of `presence-for-acts-without-a-signature` ("No fifth key") | the same: the item that keeps the latest seal must still be tagged, and a program that plants the holder's secret plants this key's handle too | the same |

**Recommendation: a.** b adds a key and a decision and protects nothing a
does not, because what makes an older or a written seal fail is the item the
holder keeps, not the key that made it.

**Decided: a.**

#### Q2. Which keychain keeps the latest seal

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **The file-based login keychain, as pledge's other items** | nothing beyond the seal | a read is refused, a replacement fails the tag, a delete stops pledge | a delete stops pledge (any program can); a planted secret (attack 15); the whole keychain put back (rollback) |
| b. **The data protection keychain** (way B): the holder in an app-like bundle with a provisioning profile, all its items under pledge's access group | the holder moves into a bundle with a profile from the developer account; every item moves (a migration, or new keys); a spike on a Mac first: does the holder get its group, and does a Secure Enclave handle work there | by Apple's text, no other program reads, changes or deletes an item; this also closes attack 15's planting | the rollback is not stated either way; a hand check |
| c. **a now, b as its own later step** | as a, then as b | as a, then as b | as a until b |

**Recommendation: c.** a gives what point 2 asks except the rollback and a
delete that stops pledge, with nothing new to build in the keychain; b is a
move of the whole holder and wants its own spike and draft.

**Decided: b**, together with XPC as one restructuring of the holder, the
experiment on the operator's Mac first.

**Under the exec finding's c** the question and the recommendation stay.
What changes is part of b's cost: the holder is started by `launchd` from a
property list, which can name the program inside an app-like bundle as
well as a bare one, so moving the holder into a bundle with a provisioning
profile no longer changes who starts it or how pledge reaches it. The
bundle, the profile, the move of every item and the spike stay. That a
launch agent of the person's GUI session counts as the "user login context"
the data protection keychain needs is read, not run.

#### Q3. Is a block signed with the person's key

The operator's point 3 names blocking among what is signed. A block only
narrows, and today it is one answer in the dialog about an unknown program,
without a presence check (`SPEC.md` section 3; the accepted
`presence-for-acts-without-a-signature`, Context: "Blocking a program only
narrows and asks nothing").

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **A block is sealed, not signed**; an admission and lifting a block are signed | nothing beyond the seal | a deleted block stops pledge, by the seal | a block lost in a rollback (What is left, 1) |
| b. **A block is signed as well** | every block waits for a finger; a block given at a locked screen or with the prompt dismissed is not kept | nothing more: a signature cannot stop a block from being dropped, only the seal can, and a dropped block is what a writer wants | the same |

**Recommendation: a.** A signature shows that the person widened something;
on a block it adds a prompt and protects nothing the seal does not.

**Decided: a.**

#### Q4. What clearing a mismatch does

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **The person accepts the file as it is**, under a presence check, and the holder seals it | one operation | nothing against the writer: the written file is taken. What is signed (admissions, anchors) still needs a good signature; a written `services.json` with moved places is taken unless the narrowing's piece is built | everything the seal was for, for that file, once the person clears it |
| b. **The file is set aside**, under a presence check: renamed with the time, kept for a look, and pledge goes on without it. Without `answers.jsonl`, `programs.json`, `broker-state.json`, `services.json` pledge starts as with a new one (asks again, takes the entries and restrictions the broker carries at the next sign-in); without `delegations.json` the requests of running agents are refused until they are started again (not verified); a mismatching record is set aside and a new chain starts with an entry naming the old one's hash. `config.json` and `own-keys.json` are cleared only by setting pledge up again | the setting aside per file, and the words in the prompt | nothing written is taken | what the person loses: admissions, delegations, the restrictions until the next sign-in |

**Recommendation: b.** A mismatch means that something other than pledge
wrote; a person under a prompt cannot judge the file, and b takes nothing
from it.

**Decided: b** ("Clearing a mismatch", above).

#### Q5. The rollback

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **Named, not closed**: `keys-on-a-mac.md` gains a row for it, with the hand check's result | the page | nothing | What is left, 1 |
| b. **The broker keeps each person's latest seal counter**: pledge shows it at each sign-in, the broker refuses a lower one | a member in the sign-in, a store at the broker (in the broker's crate and in pledge), and a remedy for a lost Mac | a put-back state is refused at the broker, so no request reaches pledge through it | a pledge that never signs in (no broker, keys in files); the time until the next sign-in |

**Recommendation: a now**, and b as its own draft if the operator wants the
rollback closed: it reaches into the broker and the sign-in, and everything
that comes back is a state pledge once wrote.

**Decided: a.**

## Decision

Decided by the operator on 2026-12-03: Q1 b of the earlier text (an
admission is signed with the person's key under a presence check), the seal
as directed in points 1 to 5, Q4 b of the earlier text, and on 2026-12-03,
22:00 UTC, the five questions above:

- **Q1 a**: the holder tags the seal's item with its own secret; no new key.
- **Q2 b**: the latest seal lives in the data protection keychain, in the
  holder's access group; the holder moves into an app-like bundle with a
  Developer ID provisioning profile together with the move to XPC, one
  restructuring
  ([`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md)),
  and the experiment on the operator's Mac comes first.
- **Q3 a**: a block is sealed, not signed; an admission and the lifting of a
  block are signed with the delegation key under a presence check.
- **Q4 b**: a file that does not match is set aside under a presence check
  and kept for a look; `config.json` and `own-keys.json` only through a new
  setup ("Clearing a mismatch").
- **Q5 a**: the rollback is named in `keys-on-a-mac.md`, not closed.

## Consequences

### The build, in order

The numbers go on from the pieces of
[`mac-holder-binds-each-request-to-pledge`](mac-holder-binds-each-request-to-pledge.md)
(1 to 9: the spike, its run, the experiment's tool, its run, the
restructured holder, pledge under c, the first approval on a Mac, the hand
test, the package's part). Built already of this draft: the narrowing's
placement (procession `9fa1582`) and the end of the one-time rebuild of
`own-keys.json` (procession `6068ee3`). Each piece below is one piece of
work and waits on that draft's piece 8 (the operator's point 5), and on the
one before it unless it says otherwise.

10. **The seal in the holder** (Mac): the operations "next", "done" and
    "read the seal" in [`holder-protocol.md`](../doc/holder-protocol.md) (a
    new version), the item in the holder's group with its label and tag,
    over XPC as that draft sets it; the fake holder and the test tool
    follow.
11. **The seal in pledge**: every write of the eight files through "next",
    write, "done"; the check at start; `state-not-sealed` in the record; a
    missing item where keys exist stops pledge; nothing of it with the
    holder in files. `SPEC.md` sections 6 (record), 7 (structure) and 8
    (platforms). With 10.
12. **Clearing a mismatch** (Q4 b), as "Clearing a mismatch" says;
    `state-set-aside` in the record; setting pledge up again sets aside
    every file. `SPEC.md` section 7.
13. **The person's signature on decisions about programs**: an admission and
    a lift of a block signed by the delegation key under a presence check,
    over the program's identity and the word, under a namespace of its own;
    verified when `programs.json` is loaded; a line without a good signature
    is unknown; every present admission is asked once more. A block is
    sealed only (Q3 a). `SPEC.md` section 3. That the holder's `sign` takes
    data that is no certificate: its request carries any `data`
    ([`holder-protocol.md`](../doc/holder-protocol.md) section 4), not tried
    for this use. Waits on 8, not on 10 to 12.
14. **The anchors signed at setup**: after the delegation key is made, the
    setup has it sign `broker` and `hosts` under the presence check that
    setup asks for; pledge checks the signature at each start and does not
    start on a mismatch. `SPEC.md` section 7, points 1 to 3. Waits on 8, not
    on 10 to 13.
15. **The pages**: `keys-on-a-mac.md` section 2 (the seal's item in the
    group), section 4 (attack 15 with the group and the seal, attack 17's
    "What is left", a row for the rollback, named and not closed (Q5 a));
    `holder-for-a-mac.md` with the hand check above. With 10 to 14.
16. **The operator's hand check** on the build of 10 to 14, as above.

### What waits on it

The acceptance of
[`city-mail-as-a-procession-service`](../../../doc/adr/city-mail-as-a-procession-service.md),
whose raising of the automatic ceiling already waits on the restructured
holder and its hand test (piece 8).

### What the pages say when it is decided

- The principle's ADR: nothing under `## Corrections`; with the seal a lost
  narrowing is seen, so the earlier Q2's correction is not needed.
- `presence-for-acts-without-a-signature`: with Q1 b of the earlier text,
  admitting is no longer an act without a signature; a later ADR that
  supersedes its first point for admissions, written when piece 13 is
  built. Its "No fifth key" stands (Q1 a).
- `mac-key-handles-and-the-identity-on-the-same-mac`: superseded by
  `mac-holder-binds-each-request-to-pledge` once that is accepted (way A
  goes); nothing under its `## Corrections`.

### Not verified

Nothing was run; no step on a Mac was taken.

- The keychain statements are Apple's text as quoted, read on 2026-12-03
  (TN3137, `kSecAttrAccessGroup`, `kSecUseDataProtectionKeychain`, "Sharing
  access to keychain items among a collection of apps", `SecItemDelete`).
  None of them states whether a file-based item's access list governs a
  delete, or anything on putting back an older store; the delete is what
  was seen on 2026-12-01.
- Where the data protection keychain's store lies, and whether a program
  of the account can put back an older copy that the system then uses: not
  stated on any page read, not measured (the rollback, Q5 a).
- That the data protection keychain refuses every program but the holder:
  Apple's text as quoted; the experiment of
  `mac-holder-binds-each-request-to-pledge` (E6 to E8) is what shows it.
  Apple's pages could not be reached from the guest when this text was
  revised; nothing was read again.
- How the seal request travels under c rests on the restructuring draft,
  which is itself read from documentation and not run.
- The command `pledge state clear` and its words are this draft's; nothing
  of them is built.
- The list of files is from the code at `df130f1`; a file opened elsewhere
  than in the places named was looked for by name and not found.
- Whether the `.new` files of an interrupted write are read at start: not
  looked at.
- The time a keychain update takes, per write of the record and of
  `answers.jsonl`: not measured. If it is long, the record's and the
  answers' seal can be taken per batch; not designed.
- Whether making the delegation key and signing the anchors fit into the
  setup's one presence check: not read.
