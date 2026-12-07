---
id: mac-snapshots-through-a-root-helper
title: On macOS a root helper, reached over XPC by the signed preserve only, takes, mounts and removes APFS snapshots; preserve carries Full Disk Access and checks it before a run
date: 2026-12-07
status: accepted
---

# On macOS a root helper, reached over XPC by the signed preserve only, takes, mounts and removes APFS snapshots; preserve carries Full Disk Access and checks it before a run

Accepted on 2026-12-07 by the mayor, as working out
[`mac-holder-binds-each-request-to-pledge`](../../p-ledge/adr/mac-holder-binds-each-request-to-pledge.md)
(XPC with a code signing requirement, the operator's choice for the same
finding), [`preserve-serves-only-its-own-uid`](preserve-serves-only-its-own-uid.md)
and requirement 8 of
[`mac-apps-from-atticus-behind-the-sockets`](../../../doc/adr/mac-apps-from-atticus-behind-the-sockets.md):
XPC in place of the Unix socket of the cut, `tmutil`, and no Apple snapshot
entitlement.

## Context

The SPEC takes from Atticus "an APFS snapshot as the source, taken and
mounted by a root daemon; Full Disk Access as a precondition that is checked
and explained" (`crates/p-reserve/SPEC.md:309-310`), names launchd "a daemon
for snapshots, an agent for the user" and the Full Disk Access preflight in
its platform table (`SPEC.md:339`, `:341`), and leaves open which part runs as
root and how the parts talk (`SPEC.md:468-469`). pledge's SPEC leaves the same
open from its side (`crates/p-ledge/SPEC.md:1250-1251`). The accepted
`preserve-serves-only-its-own-uid` says the root helper's protocol is a
separate one that its own-uid rule does not cover
(`crates/p-reserve/adr/preserve-serves-only-its-own-uid.md:30-31`).

Three accepted facts decide most of this record:

- A Unix socket gives no sound identity of the program that sends on it. The
  peer's process id and path are "information for a record, never what a
  decision rests on" (`crates/p-ermit/src/peer.rs:12-16`), and the audit
  token of a Unix socket's peer names whatever runs under that process id at
  the moment of the call, so a program that has a child connect and then
  `exec` a signed program is taken for it
  (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:16-27`).
- The operator chose, for pledge's key holder, XPC with a code signing
  requirement on the peer, "the check Apple provides for this"
  (`mac-holder-binds-each-request-to-pledge.md:43-46`). libxpc then delivers
  a message only from a sender that satisfies the requirement, taken from the
  audit token the kernel put on that message (`:91-99`). The Rust side of
  such a connection exists (`crates/p-ledge/src/holder_xpc.rs:2`, `:137`), and
  so does a listener in Swift (`crates/p-ledge/mac/src/real/XpcService.swift`).
- The apps record: "Nothing rests on the peer's code signature alone; what
  widens something has a check of its own"
  (`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:55-56`); messages
  carry codes and values, not sentences (`:44-45`).

What a root helper guards: the person's files as they were, which only that
person may read, and among them what macOS shields with Full Disk Access
(Mail, Messages, Safari, the protected folders). From whom: every other
account on the Mac, and every program of the same person that has no Full
Disk Access. The path: a request to the helper, which crosses from a user's
process into root. A mounted snapshot is a second path to the same files
under another name, so a mount that any program of the person could ask for
would open what Full Disk Access closes.

The cut of the work named "a socket with a peer check" and a wait on pledge
knowing a program by its code signature. Read against the facts above, a
Unix socket cannot carry that check at all, and XPC carries it now without
that wait. This record therefore chooses XPC.

## Decision

Each point says whether it **works out** an accepted record or the SPEC
(with the place) or is **new**.

### The helper and what it may do

1. **A launch daemon of its own, started on demand.** The helper is a small
   program, `preserve-helper`, signed under the fixed identifier
   `de.c-it-work.procession.preserve.helper`, run by `launchd` as root from
   `/Library/LaunchDaemons/de.c-it-work.procession.preserve.helper.plist`,
   which names one Mach service of the same name (`MachServices`), with no
   `RunAtLoad` and no `KeepAlive`: it starts at the first message and ends
   when it holds nothing and no connection is open. *Works out*
   `SPEC.md:309-310`, `:339`; the identifier, the path and on-demand start
   are *new*.
2. **Three verbs, no argument from the peer but a hold's number.**
   - `take`: takes a local snapshot of the Data volume
     (`/System/Volumes/Data`), mounts it read-only, not browsable, with
     owners honoured (never `noowners`), at a path the helper builds, and
     answers with a hold number and that path.
   - `release` of a hold number: unmounts and removes that snapshot.
   - `status`: the holds of this peer's user, and what this helper can do
     (its version and its verbs).
   A connection that ends releases every hold it took. *New.*
3. **Where it mounts.** Under `/private/var/run/de.c-it-work.procession.preserve.helper/`,
   owned by root, mode 0755, a directory per user, named by the user's number,
   owned by that user, mode 0700, made by the helper; in it one directory per
   hold. Anything there the helper did not make is refused, not reused. Only
   that user and root can walk into a mount, and inside it the files' own
   owners and modes hold. *New.*
4. **How it takes and removes.** By `/usr/bin/tmutil localsnapshot`, the
   snapshot's name read from what `tmutil` reports; mount by
   `/sbin/mount_apfs -s <name> -o rdonly,nobrowse`; unmount by
   `/sbin/umount`; remove by `/usr/bin/tmutil deletelocalsnapshots` with that
   snapshot's date. Fixed absolute paths, an argument list the helper builds
   only from its own values, an empty environment but `PATH=/usr/bin:/bin:/usr/sbin:/sbin`.
   The other way, `fs_snapshot_create` with names of our own, needs an
   entitlement Apple grants on request; it is not taken. *New.*
5. **What it records.** The snapshots it took, by exact name, in
   `/private/var/db/de.c-it-work.procession.preserve.helper/`, root's, mode
   0700, written before it answers `take`. At its start it unmounts and
   removes every snapshot named there, so a helper that died leaves nothing
   held. *New.*
6. **Limits.** One hold per user at a time; a second `take` from the same
   user is refused with a code. A hold has no age limit while its connection
   lives: a first backup can take days, and the hold ends with preserve's run.
   *New.*

### What the helper never does

- Takes a path, a name, a volume, an option or a program from a peer.
- Mounts writable, mounts anywhere but under its own directory, or follows a
  link there.
- Removes or unmounts a snapshot it did not take: Time Machine's and every
  other snapshot are not its own, even under the same naming.
- Reads, writes or lists a file of a snapshot; logs a file name; opens the
  network; touches a keychain.
- Serves a peer of user 0, or answers a peer about another user's holds.

*Works out* `preserve-serves-only-its-own-uid.md:30-31` (the helper's own
protocol) and the reason of that record: what a client names, root does not
write.

### The peer check

7. **XPC with a code signing requirement on the peer.** The helper's listener
   sets on each connection the requirement of preserve: Apple's anchor for a
   Developer ID, the operator's team, the identifier
   `de.c-it-work.procession.preserve` (`doc/mvp-install.md:404-418`).
   libxpc delivers nothing a program of another signature sent. preserve,
   as the client, sets the helper's requirement in turn (team and
   `de.c-it-work.procession.preserve.helper`), as pledge does on the holder
   (`holder_xpc.rs:137`). *Works out*
   `mac-holder-binds-each-request-to-pledge.md:43-46`, `:91-99`.
8. **The user from the same token.** The helper reads the peer's user from
   the connection (`xpc_connection_get_euid`) and scopes every hold, path and
   answer to it. So the signature decides *which program* may ask, and the
   user decides *whose* hold and directory; a signed preserve of user A gets
   nothing of user B. *Works out* `mac-apps-from-atticus-behind-the-sockets.md:55-56`.
9. **The check that widens has its own.** The one thing a mount widens is
   reading what Full Disk Access shields. preserve asks the helper for `take`
   only after its own preflight passed (point 11), so a mount is asked only by
   a process that may read those files already. This rests on preserve's code,
   which the signature fixes. *Works out* `SPEC.md:310` with
   `mac-apps-from-atticus-behind-the-sockets.md:55-56`; *new* as a rule.
10. **No wait on pledge's recognition of programs.** That work (pledge knowing
    a program on its SSH agent socket by its code signature) is not needed
    here; it stays the condition for preserve's bound key, not for the helper.
    *New*: changes the order in the cut of the work.

The XPC code is not copied: the Rust client of `holder_xpc.rs` and the Swift
listener of `XpcService.swift` move to where both pledge and preserve use
them, the builder's choice of place. *New.*

### Full Disk Access

11. **On preserve, and checked.** Full Disk Access is granted to preserve
    (`de.c-it-work.procession.preserve`); the grant follows the team and the
    identifier and so outlives a release (`doc/mvp-install.md:404-418`).
    preserve checks it, before every run and in `status`, by opening read-only,
    and closing unread, one file that macOS shields with Full Disk Access
    only; the file is fixed by the hand check below. The answer is a code:
    `granted`, `missing`, `unknown`. macOS judges the responsible process:
    preserve started by its launch agent is judged itself, preserve started in
    Terminal is judged as Terminal. The check tests the process as it runs, so
    it is right in both cases. *Works out* `SPEC.md:310`, `:341`.
12. **Explained, by the front end.** The daemon sends the code; the command
    line and the app say what it means and how to grant it (System Settings,
    Privacy and Security, Full Disk Access, add `/usr/local/bin/preserve`), the
    app with a button that opens that pane. *Works out*
    `mac-apps-from-atticus-behind-the-sockets.md:44-45`.
13. **A run without it does not start.** It is a `failed` ledger entry with
    the cause `no-full-disk-access`, beside `interrupted` (`SPEC.md:145-146`).
    It is a warning in `health` until the pair's age makes it critical, by the
    existing rule (`SPEC.md:149-173`). A run with gaps the person did not
    choose is not counted as a snapshot. *New* (a value of the cause).
14. **Whether the helper needs Full Disk Access too** is measured, not
    assumed (hand check H3). If `mount_apfs -s` needs it, the helper's
    identifier gets it as well, the helper answers `take` with the code
    `helper-needs-full-disk-access`, and preserve's preflight reports it in the
    same way. *New.*

### What preserve does with a hold

15. preserve reads a source from the mount and records it under its path on
    the volume, never under the mount's path. A source not on the Data volume
    is read live, and the run records per source whether it was read from a
    snapshot or live. If the helper cannot be reached or refuses, the run
    reads live only where the configuration allows it; by default it fails
    with the helper's code as the cause. *New.*

### What the package installs and what uninstall removes

Beside the table of `doc/mvp-install.md:761-769`:

| Where | What | Owner, mode |
|---|---|---|
| `/usr/local/libexec/preserve/preserve-helper` | the helper, signed under `de.c-it-work.procession.preserve.helper`, hardened runtime | root:wheel, 0755 |
| `/Library/LaunchDaemons/de.c-it-work.procession.preserve.helper.plist` | the helper's launch daemon, its one Mach service | root:wheel, 0644 |

- The helper is in `sign-mac.sh`'s list of what it signs, under its own
  identifier, which never changes. *Works out* `doc/mvp-install.md:404-418`.
- `preinstall` ends it (`launchctl bootout system/de.c-it-work.procession.preserve.helper`),
  which releases every hold; `postinstall` loads it
  (`launchctl bootstrap system <property list>`). As today's scripts, they
  fail no installation (`doc/mvp-install.md:780-785`). *Works out* that place.
- As for the dialog program, the helper's directory and every directory above
  it are root's and writable by nobody else; the property list names the
  helper by that path. *Works out* `doc/mvp-install.md:772-774`.
- `uninstall.sh` ends the helper, removes what its record still names (by
  exact name, with `tmutil deletelocalsnapshots`), then the record's
  directory, the mount directory, the property list and the helper, and
  resets Full Disk Access of the two identifiers
  (`tccutil reset SystemPolicyAllFiles <identifier>`), failing on none of the
  last. preserve's own launch agent is the package work's, beside it.
  *New.*

### Hand checks on a Mac, by property

Each on the commit it is run on, by the operator, recorded with property,
date, commit, macOS version and result. Whether each holds is not known now;
none has run.

- H1 `helper_serves_only_the_signed_preserve`: a program of the operator's
  team under another identifier, and an unsigned one, connect to the helper's
  service; nothing they send is answered. The signed preserve is answered.
- H2 `exec_after_connect_is_not_preserve`: a program connects, sends `take`
  after it has `exec`'d the signed preserve while a copy of the connection
  stays with it; the first message is refused (the holder record's exec
  finding, on this service).
- H3 `helper_mounts_with_or_without_full_disk_access`: on a Mac where the
  helper is not in Full Disk Access, `take` either mounts or answers
  `helper-needs-full-disk-access`; the record says which, and that decides
  point 14.
- H4 `mount_is_read_only_and_owners_hold`: as the person, a write under the
  mount fails; a file of another account mode 0600 in the snapshot cannot be
  read through the mount by the person.
- H5 `other_user_cannot_enter_the_mount`: a second account cannot list the
  first account's mount directory.
- H6 `end_of_connection_releases`: preserve is killed during a run; the mount
  is gone and the snapshot removed (`tmutil listlocalsnapshots /` no longer
  names it).
- H7 `helper_removes_only_its_own`: with a Time Machine snapshot present, a
  helper start after a kill, and `uninstall.sh`, leave that snapshot in place.
- H8 `preflight_names_missing_full_disk_access`: preserve without the grant
  reports `missing` in `status`, a run is `failed` with
  `no-full-disk-access`; after the grant, `granted` and the run proceeds. The
  same with preserve started in Terminal, where Terminal's grant decides.
- H9 `tmutil_snapshot_holds_the_data_volume`: which volumes
  `tmutil localsnapshot` snapshots on that macOS version, and that the Data
  volume's snapshot mounts by the name read from it.
- H10 `uninstall_leaves_no_helper`: after `uninstall.sh`, no property list,
  no helper, no record, no mount directory, no snapshot of the helper's, and
  no Full Disk Access entry for the two identifiers.

### Pieces to build, in order

1. The XPC client and listener in a place both pledge and preserve use
   (moved, not copied), with pledge's holder on it unchanged.
2. `preserve-helper`: the three verbs, the record and its start, the paths of
   point 3, the commands of point 4, the peer check of points 7 and 8; the
   commands behind a seam so that the verbs, the limits and the record are
   tested on Linux with the commands faked, as the holder's XPC is modelled
   on Linux.
3. preserve: the client, the Full Disk Access preflight with its code and
   the ledger cause, a run reading from a hold with paths mapped back, and
   per source snapshot or live.
4. The package: the helper, its property list, the install scripts,
   `sign-mac.sh`, `uninstall.sh`.
5. The hand script of H1 to H10, complete for the operator.

## Consequences

- The question of `SPEC.md:468-469` and `crates/p-ledge/SPEC.md:1250-1251` is
  answered; both lines say so since this record was accepted.
- The helper waits on no work of pledge's. How pledge offers preserve its
  bound key is the draft
  [`preserves-bound-key-only-over-xpc`](../../../doc/adr/preserves-bound-key-only-over-xpc.md).
- A person grants Full Disk Access once to preserve, perhaps once to the
  helper (H3). A managed Mac can grant it by a profile; whether the Macs of a
  site get it that way is the site's question, not this record's.
- What any program of the person could read through preserve's own socket,
  which carries Full Disk Access, is answered by
  [`what-widens-on-preserves-socket`](../../../doc/adr/what-widens-on-preserves-socket.md)
  (accepted on 2026-12-07): reading a repository's contents on a Mac needs the
  person's yes. The helper adds no path beyond that one.
- Snapshots by `tmutil` are named like Time Machine's and macOS may thin them
  under low space; a hold whose snapshot vanished fails its run with a code,
  and the next run takes a new one.
- No question to the operator: every choice here works out an accepted record
  or has the one answer an administrator gives. The one place an answer of
  the operator's would change is point 4: Apple's snapshot entitlement, asked
  for under the operator's Apple account, would replace `tmutil` with names
  of our own.

## Corrections

- 2026-12-07: point 13 and point 14 name the ledger causes
  `no-full-disk-access` and `helper-needs-full-disk-access`, and point 11
  puts the check's answer in `status` without a name. A cause reaches
  preserve's socket (a pair's health in `status`, `health` and the `health`
  event), and point 12 says it works out
  [`mac-apps-from-atticus-behind-the-sockets`](../../../doc/adr/mac-apps-from-atticus-behind-the-sockets.md),
  whose requirement 4 is "No nouns of one platform in the messages"
  (`:46`); the socket page states the same rule
  (`doc/socket-protocol.md`, "Codes per meaning, no nouns of one
  platform"). The names are therefore wrong, not the decision. The causes
  are `no-file-access` (point 13) and `helper-needs-file-access` (point 14),
  and the answer of point 11 is the member `file_access` of `status`, with
  the values `granted`, `missing`, `unknown`, as the socket page says. The
  helper's own protocol (`doc/helper-protocol.md`), which only Mac programs
  speak, keeps its code `helper-needs-full-disk-access`; preserve records it
  as `helper-needs-file-access`. The front ends' words (point 12) still name
  Full Disk Access and the settings pane. H8 reads: `status` gives
  `file_access` `missing`, a run is `failed` with `no-file-access`. Nothing
  else of the decision changes.
- 2026-12-07: "The XPC code is not copied: the Rust client of
  `holder_xpc.rs` and the Swift listener of `XpcService.swift` move to where
  both pledge and preserve use them", and piece 1, "The XPC client and
  listener in a place both pledge and preserve use (moved, not copied)". The
  helper of point 2 is a Rust program, tested on Linux with its commands
  faked, so a Swift listener could serve it only as a Swift library linked
  into it; the statement assumed one listener both could share, and there is
  none in Swift. What both use is the Rust module `p_ermit::xpc`
  (`crates/p-ermit/src/xpc.rs`): `connect` for pledge's client of its key
  holder and for preserve's client of the helper, and `serve`, the listener
  that sets the peer's code signing requirement on each connection before it
  delivers anything and cancels a connection that does not take it
  (`crates/p-ermit/src/xpc/mac.rs`), for the helper; beside it the model of
  libxpc that tests a caller on Linux. `XpcService.swift`, `XpcFrame.swift`
  and `Xpc.h` stay with pledge's key holder, a Swift program and their only
  user. So the peer check of points 7 and 8 has two implementations, one per
  language, each one call of libxpc's
  `xpc_connection_set_peer_code_signing_requirement`; H1 and H2 test the
  Rust one on the helper, the key holder's own hand checks the Swift one.
  Piece 1 is done in that form. The decision, XPC with a code signing
  requirement on each side and no copy of the libxpc calls within a
  language, is unchanged.
