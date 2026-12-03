# The key holder for a Mac: how it is built and what its tests show

*Explanation.*

`pledge-key-holder` is a program in Swift ([`../mac/`](../mac/)) that holds pledge's keys in the Secure Enclave and speaks
[the key holder protocol](holder-protocol.md) over the one connection it
accepts on its standard input, a listening socket (section 2 of the
protocol). It takes no argument and reads no setting and no environment
variable. `pledge serve` starts a holder where `config.json` names it, as two
processes, one for the keys that ask and one for the others (`../SPEC.md`,
section 8). For checks by hand `pledge-key-holder-drive` does what pledge
does. The hand check of an approval through pledge itself is
[the first approval on a Mac](first-approval-on-a-mac.md). What the keys are
protected by is [where the keys are on a Mac](keys-on-a-mac.md).

## Building

In `crates/p-ledge/mac`, with the Command Line Tools (no Xcode, no SwiftPM):

| Command | Makes |
|---|---|
| `make program TEAM_ID=... CALLER_ID=...` | `mac/build/pledge-key-holder`, the real one, for a build signed by that team, which answers the program of that team signed under `CALLER_ID` |
| `make fake` | `mac/build/pledge-key-holder-fake`, with software keys |
| `make drive` | `mac/build/pledge-key-holder-drive`, which speaks to a holder by hand |
| `make spike TEAM_ID=... SPIKE_ID=...` | the two programs of the spike of the holder under XPC (`mac/build/xpc-spike-listen`, `mac/build/xpc-spike-send`), the listener's property list and `get-task-allow.plist` |
| `make spike-bundle TEAM_ID=... SPIKE_ID=... PROFILE=...` | for the experiment on the data protection keychain, from the spike's two programs and the provisioning profile at `PROFILE`: the bundles `mac/build/xpc-spike.app` (the listener) and `mac/build/xpc-spike-thief.app` (the sender), two entitlements files and the property list of the bundled listener |
| `make test` | the tests; builds the real program for no team (`mac/build/pledge-key-holder-no-team`) and the one with the fake, and starts neither |
| `make clean` | removes `mac/build/`, which holds everything that is built |

`TEAM_ID` is the ten characters in parentheses at the end of the signing
identity's name. `CALLER_ID` is the code signing identifier pledge is signed
under; `make program` refuses without it, so that no build of the real holder
answers any caller. The program is of use only once it is signed by that team,
with the hardened runtime and without entitlements. It reads its own signature
at its start, and any other build says why on its standard error and ends with
status 2 before it touches the keychain. Nothing here signs.

## How it is made

| File | What |
|---|---|
| `mac/src/Wire.swift`, `mac/src/Messages.swift` | the bytes of the protocol, both ways |
| `mac/src/Endings.swift` | the one table of error domain and code, and the ending each pair has |
| `mac/src/Words.swift` | the fixed words and what fits after them |
| `mac/src/Call.swift`, `mac/src/Server.swift` | one call at a time, stop, the deadline, the end of either side |
| `mac/src/Holder.swift` | the operations, on a signer and a store |
| `mac/src/Signer.swift` | the signer's protocol, the handle, the public blob and the signature blob |
| `mac/src/KeyStore.swift` | the keychain's protocol, and what lies in which item |
| `mac/src/BuildSignature.swift` | what the program must be signed with |
| `mac/src/Entry.swift`, `mac/src/Start.swift` | the one connection accepted on standard input, and the order of the start |
| `mac/src/Caller.swift` | who is answered: the judgement of what was read about the caller |
| `mac/src/real/` | the Secure Enclave, the login keychain, the program's own signature, the reading of the caller through its audit token |
| `mac/src/fake/` | what stands in for them |
| `mac/tools/drive/` | the tool for checks by hand |
| `mac/spike/` | the spike of the holder under XPC and the experiment on the data protection keychain: a listener `launchd` starts and a sender, no part of the holder; it takes the requirement's text from `mac/src/Caller.swift` |

The Makefile compiles `mac/src/real/` or `mac/src/fake/`, never both: which one a
program has is fixed when it is built.

**A context** is made inside a call, for one signature or one check, and
invalidated before the call returns, on every path. A thread of that call waits
for the deadline and for stop and invalidates it then; a yes that comes after
that is not taken.

**A key** is two items of the login keychain, each with an access list that
names this program and nobody else. Beside them the holder keeps one item
with a secret of its own:

| Service | Secret |
|---|---|
| `pledge-key-holder.secret` | the holder's own secret: 32 random bytes from the system. One item, of the account `own` |
| `pledge-key-holder.key` | the description (public blob, meta, protection, purpose) and a tag over it |
| `pledge-key-holder.handle` | the description once more, the handle, and a tag over both |
| `pledge-key-holder.ended` | only for a key that can no longer sign: a mark |

The account of a key's items is the SHA-256 of its public blob. An access
list keeps another program from reading an item (K2). It does not keep it
from deleting an item or from putting another in its place (seen 2026-12-01).
So the holder tells its own items by a tag
([`../adr/mac-holder-tags-its-own-keys.md`](../adr/mac-holder-tags-its-own-keys.md)):

- **The secret** is made with the first key, in the same call, and deleted
  with the last. It is read at the start of a call and let go at its end, as
  a handle is; it is never printed and never written anywhere else.
- **A tag** is HMAC-SHA-256 with the secret, over a word for the kind of item
  and what the item holds. No other program can read the secret, so none can
  make a good tag.
- **An item without a good tag is no key.** What is not there, cannot be
  read, does not read or has another tag counts for nothing. A key the
  holder made is known by either of its two items; it signs only if both are
  its own, of one description, and no mark says it ended. So a whole key of
  another program's making is not listed and never used; a key of the
  holder's own whose handle or description was deleted or replaced is listed
  as ended, with the description the holder stored, and signs nothing; and a
  key can sign under no other purpose, words or meta than it was made with.
- **The tags are checked at every list and again at every use**, each time
  from the keychain. Listing reads each handle for that and uses nothing of
  it; words that do not fit are refused before a handle is read.
- **The holder tags only what it makes**, in the call that makes it, and
  never tags again. Without its secret it has no key: where the secret is
  gone, nothing is listed and a new key gets a new secret; where another
  item lies in its place that cannot be read or is no secret, list and every
  use fail with the reason, no key is made, and the item is left as it is.
  Retiring a key deletes what lies in its items' places, whoever put it
  there.

What the tag cannot show: a secret that another program put there itself,
before the holder made its first key or in place of the holder's, reads like
the holder's own (attack 15 of [where the keys are on a Mac](keys-on-a-mac.md)).

The keychain never shows a dialog for this program
(`SecKeychainSetUserInteractionAllowed`): what would need one is refused, and
an item the holder is refused is not its own.

## Who it answers

The decision is the accepted ADR
[`mac-holder-answers-only-an-allowed-caller`](../adr/mac-holder-answers-only-an-allowed-caller.md).
It is **built, not shown**: nothing of it has run on a Mac.

The holder reads its own signature, then accepts one connection on its
standard input, closes the listening socket, reads the audit token of the
connection (`LOCAL_PEERTOKEN`) and looks at the process that token names:

- its effective and real user are the holder's own;
- its running code satisfies a requirement on a Developer ID Application
  certificate of the holder's team under the identifier `CALLER_ID`;
- by its dynamic status it is valid, runs with the hardened runtime, is not
  signed ad hoc and is not debugged;
- the kernel holds none of `com.apple.security.get-task-allow`,
  `com.apple.security.cs.disable-library-validation` and
  `com.apple.security.cs.allow-dyld-environment-variables` for it.

Anything that cannot be read refuses. A connection that does not pass is
closed without a byte, standard error says `the caller is not allowed:` and
the reason, and the holder ends with status 2. The keychain is opened only
after a caller passed. There is no list and no way to add a caller.

**What the kernel's published source says against it.** The decision was
taken on the reading that the token is that of the process at `connect`.
Apple's source of XNU, tag `xnu-12377.1.9`, reads otherwise (the ADR,
"Corrections"): `LOCAL_PEERTOKEN` gives the token, at the time of the
question, of whatever then runs under the process id that last connected,
sent, received or polled on the connecting socket, and `exec` keeps that id.
If the Mac's kernel does the same, the check refuses a program that connects
and speaks as itself, and answers a program that has that process become
pledge by `exec` while another process keeps the connection. Nothing here
says that the holder answers pledge alone. The operator decided on
2026-12-03 what is to bind the holder to pledge instead: the holder becomes
a `launchd` service reached over XPC, which checks each message against
pledge's code signing requirement. The draft
[`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md)
(proposed) works it out, with the hand test that replaces the section "Who
the holder answers" below; the holder under XPC is not built. Of it only the
spike that goes first is, with the verbs and the bundle of the draft's
experiment on the data protection keychain (`mac/spike/`), and it has not been
compiled or run.
The kernel of the macOS the owner runs was not read, and nothing was run.

pledge's own check of the socket it made, that the listener is its own
process (`LOCAL_PEERPID`, before the holder is started), agrees with the same
source (`bsd/kern/uipc_socket2.c`: the new end takes the listener's last
user) and was not run on a Mac either. The tool does the same check at every
call, and says `the listener's process id is` if it fails; pledge then says
`another process listens on the key holder's socket` and starts no holder.

## The fake

`pledge-key-holder-fake` has P-256 keys in software, made new at each start and
kept nowhere, and the keychain in memory. It answers any caller: in place of
the reading of the audit token stands a check whose answer a test gives. The
last word of a prompt in square
brackets is what happens at it, for example `[cancel]`, `[hold]`, `[locked]`;
`mac/src/fake/FakeSigner.swift` has all of them. It models what was observed on a
Mac: the endings as pairs of domain and code, a prompt that has no end of its
own, a context that signs again unasked once it was answered, a handle that is
gone or refused. Its keychain takes what a test puts into it, so the tests
model the items another program could plant: a good tag, none, a wrong one,
the secret gone or replaced, and a whole planted key that the holder can read.

**It is a check of** the protocol in both directions, the one accepted
connection, the judgement of a caller, the endings table, the deadline and
stop, the prompt's words, one context per signature, the layout of the items
and their tags, and that the signatures verify with `ssh-keygen`.

**It is no check of** the audit token and what is read through it, the Secure
Enclave, the prompt and what it shows, the pairs the system really gives, the keychain and its access lists, the
signature and the hardened runtime of a build. Only a signed build on a Mac,
started by a person, shows those.

`cargo test -p p-ledge` drives the fake with pledge's own client where
`mac/build/pledge-key-holder-fake` is built and not older than its sources;
otherwise those tests say `SKIPPED`, and fail under
`PLEDGE_REQUIRE_SWIFT_HOLDER=1`.

## The first signed run

A hand check for the owner, on their own Mac, in a terminal of the logged-in
session (not over `ssh`), with the network up (the signature takes a
timestamp). It is the first time the real program starts, makes a key and
shows a prompt. It is valid for the commit it ran on: record the date,
`git rev-parse HEAD`, `sw_vers` and what each step showed. Where a step shows
something else than it says, write down the whole line and go on, unless the
step says stop. A step marked **to see** has no known answer. What the run of
2026-12-01 (macOS 27.2) showed is written at its step as seen.

The tool starts one holder at each call, which ends with it. The keys it makes
carry the description `made by hand with pledge-key-holder-drive`, and it
retires no other key. At no step may the keychain show a dialog for the
holder: every dialog of the keychain below is for `codesign` or `security`.

From the root of the checkout, in zsh. The values are set once; the three
`...` are the owner's:

```sh
cd crates/p-ledge/mac
make clean && make drive
TEAM=...       # the ten characters in parentheses at the end of the identity's name
IDENTITY=...   # the 40 hex digits before that name in: security find-identity -v -p codesigning
CALLER_ID=...  # an identifier for this run only, in reverse-DNS form, for example de.example.pledge-try
HOLDER_ID=$CALLER_ID.holder
H=$PWD/build/pledge-key-holder
D=$PWD/build/pledge-key-holder-drive
cp $D $PWD/build/pledge-key-holder-drive-signed
S=$PWD/build/pledge-key-holder-drive-signed
```

The second line builds the tool that speaks to a holder: one `swiftc` line.
`$D` stays unsigned; `$S` is its copy, which step 8a signs under `CALLER_ID`,
so that to the holder of this run it is pledge. No second caller exists for
it. The release's identifiers for the holder and for pledge are not fixed
yet. An item is given only to a build of the same team under the same
identifier, so the keys of this run are of use to this run only, and its last
steps remove them.

### Builds that must refuse, and the signed one

| | Command | What to see |
|---|---|---|
| 0 | `make program TEAM_ID=$TEAM` | `make` stops: `CALLER_ID is required`; nothing built |
| 1 | `make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID` | one `swiftc` line; three warnings, each for a keychain call deprecated in macOS 10.10; no error |
| 2 | `$D $H list` | `pledge-key-holder: this build makes and uses no key: it is not signed with the developer identity it was built for`, then `the holder closed the connection before the version reply` and `the holder ended (status 2)`; no dialog |
| 3 | `codesign --force --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| 4 | `$D $H list` | `this build makes and uses no key: it is signed without the hardened runtime`, then the two lines of step 2; no dialog |
| 5 | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` | as 3 |
| 6 | `codesign --verify --strict --verbose=2 $H` | `valid on disk` and `satisfies its Designated Requirement` |
| 7 | `codesign --display --verbose=4 $H` | `Identifier=` with the identifier, `flags=0x10000(runtime)`, `Authority=Developer ID Application:` with the identity's name, `TeamIdentifier=` with the team, a `Timestamp=` line |
| 8 | `codesign --display --entitlements - $H` | the `Executable=` line and nothing after it |

### Who the holder answers

The hand test of the ADR
[`mac-holder-answers-only-an-allowed-caller`](../adr/mac-holder-answers-only-an-allowed-caller.md):
the evidence before the check of a caller is trusted. **Not to be run on
this build**: the holder over the socket is to be replaced by the holder
under XPC ("Who it answers", above), whose build brings the hand test that
takes this section's place. These steps make no key
and need none: the holder refuses before the keychain. The tool's words
(`the holder closed the connection before the version reply`,
`the holder ended (status 2)`) are fixed; the holder's words after
`the caller is not allowed:` name the check that failed: write them down as
they come. At no step of this table does a prompt or a dialog come, but for
`codesign`.

| | Command | What to see |
|---|---|---|
| 8a | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as 3 |
| 8b | `$D $H list` | the unsigned tool: `pledge-key-holder: the caller is not allowed:` and the reason (expected: `it is not signed as pledge of the holder's team: status` and a number), then `the holder closed the connection before the version reply` and `the holder ended (status 2)` |
| 8c | `$S $H list` | the signed tool: `version 1, asks: true` and nothing else. **Stop** if 8b or 8c shows otherwise |
| 8d | `$D --exec-after-connect $S $H list` | **the test**: the unsigned tool connects, becomes the signed one by `exec`, the signed one starts the holder, and the holder is to refuse: `the caller is not allowed:` and the reason (write it down as it comes), then the two lines of 8b. **Stop** and write down every line if it says `version 1`: the audit token does not hold against `exec`, and the check is not trusted. By the kernel's published source ("Who it answers", above) `version 1` is what to expect |
| 8e | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S`, then `$S $H list` | the keychain's prompt as 3; then refused as 8b: the right team under another identifier is not pledge |
| 8f | `codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S`, then `$S $H list` | as 8e, with the reason `it runs without the hardened runtime`: the right identifier without it is refused |
| 8g | `pgrep -fl pledge-key-holder` | nothing: no holder is left |
| 8h | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as 3. `$S`, signed so, is the tool of every step from here on |

### The start, and a key that does not ask

| | Command | What to see |
|---|---|---|
| 9 | `$S $H list` | `version 1, asks: true` and nothing else; no dialog. **Stop** at `makes and uses no key` (a good build is refused, and the reason is the finding) and at `cannot start` |
| 10 | `$S $H create automatic` | `made`, the key's line `ecdsa-sha2-nistp256 AAAA...`, and `keychain account` with 64 hex digits; no prompt, no dialog |
| 11 | `$S $H create confirmed` | the same: making a key with presence asks nobody |
| 12 | `$S $H list` | both keys, numbered `0` and `1`: one `automatic, protection none`, one `confirmed, protection presence`, each with its line and its account. The four values below come from these lines |

Set four shell values once, from the list of step 12, and type them from here
on as `$A`, `$C`, `$ACCOUNT` and `$LINE`. What stands after each `=` below
only shows the form: `A` is the number in front of the automatic key, `C` the
number in front of the confirmed key, `ACCOUNT` the 64 hex digits after
`keychain account` of the automatic key, `LINE` the confirmed key's line from
`ecdsa-sha2-nistp256` to the end of the long word after it.

```sh
A=0
C=1
ACCOUNT=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
LINE='ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBB...'
```

A key's number is its place in the list. It stays while both keys are there,
also for a key shown with `ENDED`; after a retire the keys left are numbered
anew from `0` (step 40).

| | Command | What to see |
|---|---|---|
| 13 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT`, then `security find-generic-password -s pledge-key-holder.secret -a own` | the item's attributes, among them `"labl"<blob>="pledge key, automatic, handle"`; then those of the holder's own secret, made with the first key, with `"labl"<blob>="pledge key holder, its own secret"`. No dialog, no secret |
| 14 | `$S $H sign $A --times 3` | three times `done, a signature of` about 100 `bytes`, at once; no prompt, no dialog |
| 15 | `pgrep -fl pledge-key-holder` | nothing: no holder is left |

### The prompt

Touch nothing unless the step says so.

| | Command | What to see |
|---|---|---|
| 16 | `$S $H sign $C`, touch | the system's prompt for Touch ID. After the system's own first words (the earlier hand checks expected the program's name and `is trying to`) it says `pledge (approval): check the key holder by hand`: write down the whole text. Then `done, a signature of` about 100 `bytes`. **Stop** if no prompt comes and it says `failed, system:`: turning the keychain's dialogs off would then reach the prompt; write down domain and code |
| 17 | `$S $H sign $C --times 2`, touch twice | two prompts, one after the other. One prompt for both signatures is a finding |
| 18 | `$S $H sign $C`, **Use Password**, the login password | `done` |
| 19 | `$S $H sign $C`, **Cancel** | `declined` |
| 20 | `$S $H sign $C --timeout 5000` | the prompt goes away by itself; `after 5.0 s: closed at the deadline` |
| 21 | `$S $H sign $C --stop-after 3000` | `stop`, the prompt goes away, `after 3.0 s: closed by stop` |
| 22 | `$S $H sign $C --stop-after 0`, five times | `closed by stop`, with a prompt for a moment or with none. Seen 2026-12-01, fourteen times in a row: no prompt, and never `failed, system: com.apple.LocalAuthentication -10` (a stop that came between making the context and showing the prompt would give it). After that many stops in a row the next call can answer `cannot ask now` once (seen 3 seconds later), and the call after it prompts again: the system is still busy with the stopped rounds. It is no refusal |
| 23 | `sleep 8; $S $H sign $C`, lock the screen at once (Control-Command-Q), unlock after 20 seconds | `after 0.0 s: cannot ask now`, and no prompt waits behind the lock |
| 24 | `$S $H sign $C`, three times a finger that is not enrolled | after the third try the prompt asks for the password (seen 2026-12-01); **Cancel**: `declined`. The password would sign: user presence is Touch ID or the login password. `failed, notRecognised: com.apple.LocalAuthentication -1` was not seen for a key with user presence |
| 25 | `$S $H check`, touch | the prompt says `pledge (confirm): check the key holder by hand`; `done` |
| 26 | the four lines below, a touch at the second | `wrote` and the file's name, then `Good "file" signature for tester with ECDSA key SHA256:` and the key's fingerprint |
| 27 | optional: add a finger in System Settings, Touch ID & Password; then `$S $H sign $C`, touch | `done`: a key with user presence is not bound to the set of fingers. **To see:** `key ended` here, or at any step for a key whose handle nobody deleted, is `CryptoTokenKit` -3; the key is then listed with `ENDED` and has a third item, of the service `pledge-key-holder.ended` |

```sh
T=`mktemp -d`; echo 'first signed run' > $T/message
$S $H sshsig $C file $T/message
echo "tester $LINE" > $T/allowed
ssh-keygen -Y verify -f $T/allowed -I tester -n file -s $T/message.sig < $T/message
```

### Another program

`security` stands for any other program of the person.

| | Command | What to see |
|---|---|---|
| 28 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT -w` | the keychain's dialog asks for its password, for `security`: **Deny**. An error and no secret. That the dialog comes also shows that the holder turned dialogs off for itself only |
| 29 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | `password has been deleted.`, and no dialog (seen 2026-12-01): nothing stands against another program deleting an item. If nothing was deleted, go on at 40 |
| 30 | `$S $H list` | the automatic key, now with `ENDED` |
| 31 | `$S $H sign $A` | `key ended`, at once; never `done` |
| 32 | `security add-generic-password -s pledge-key-holder.handle -a $ACCOUNT -l planted -w planted` | no output: another program's item lies in the handle's place |
| 33 | `$S $H list`, then `$S $H sign $A` | the key with `ENDED`, as before the item was planted: what the holder cannot read is not its own. Then `key ended`, at once, never `done`, and no dialog of the keychain: one here would wait past every deadline. Not seen yet: the run of 2026-12-01, before the holder tagged its items, showed the key without `ENDED`, which was the fault, and `failed, system: NSOSStatusErrorDomain -25293` with the keychain's text, without a dialog |
| 34 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | `password has been deleted.` |

### A planted key

A whole key of another program's making, readable by any program: a
description and a handle that read as the holder's own do, with 32 zero bytes
where the holder's tag would stand. The three values are fixed, and a test
checks that only the tag stands between them and a key. None of this is seen
on a Mac yet.

```sh
PLANTED=7ab64cb2bfcd77995e0aeb68ac90b34e8e594c1e923242a4ba75aa75747ad4e4
PLANTED_KEY=020000008201000000680000001365636473612d736861322d6e69737470323536000000086e697374703235360000004104111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111110000000f706c616e7465642062792068616e640004000000200000000000000000000000000000000000000000000000000000000000000000
PLANTED_HANDLE=020000008201000000680000001365636473612d736861322d6e69737470323536000000086e697374703235360000004104111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111110000000f706c616e7465642062792068616e640004000000202222222222222222222222222222222222222222222222222222222222222222000000200000000000000000000000000000000000000000000000000000000000000000
```

| | Command | What to see |
|---|---|---|
| 35 | `security add-generic-password -s pledge-key-holder.key -a $PLANTED -l planted -X $PLANTED_KEY -A` | no output: a description that any program can read |
| 36 | `security add-generic-password -s pledge-key-holder.handle -a $PLANTED -l planted -X $PLANTED_HANDLE -A` | no output: with it a whole key lies in the keychain |
| 37 | `$S $H list` | the two keys of step 30 and no third; no dialog, no error: what has no good tag is no key. **Stop** if a third key is listed, `automatic, protection none` with the description `planted by hand`: the tag does not hold |
| 38 | `$S $H sign 2` | `no key of that number`: the tool takes a key by its number in the list, and the planted one has none. That a signature naming a planted key is refused is shown by the tests with the fake |
| 39 | `security find-generic-password -s pledge-key-holder.key -a $PLANTED`, then `security delete-generic-password -s pledge-key-holder.key -a $PLANTED`, then `security delete-generic-password -s pledge-key-holder.handle -a $PLANTED` | the item's attributes with `"labl"<blob>="planted"`: the holder left it as it was. Then twice `password has been deleted.` |

### Undo

| | Command | What to see |
|---|---|---|
| 40 | `$S $H list`, then `$S $H retire 0`, and both once more | each time the key numbered `0` in the list just printed goes: after a retire the key that is left is numbered anew, so `$A` and `$C` no longer hold (seen 2026-12-01: `no key of that number` for the old number). The confirmed key asks once more (`pledge (approval): check the key holder by hand`), touch: `done`. A key without presence, or one with `ENDED`: `done` at once |
| 41 | `$S $H list` | `version 1, asks: true` and nothing else |
| 42 | `security find-generic-password -s pledge-key-holder.key`, and the same with `pledge-key-holder.handle`, `pledge-key-holder.ended` and `pledge-key-holder.secret` | four times `The specified item could not be found in the keychain.`: the holder's secret went with its last key |
| 43 | only for what 42 still finds: set `LEFT_SERVICE` and `LEFT_ACCOUNT` to the `svce` and the `acct` it prints, then `security delete-generic-password -s $LEFT_SERVICE -a $LEFT_ACCOUNT` | `password has been deleted.`; then 42 again |
| 44 | `make clean; rm -r $T` | `build/`, with the signed programs, is gone |

Not in this run: `pledge serve` starting the holder (that is
[the first approval on a Mac](first-approval-on-a-mac.md)), a deadline that
passes while the Mac sleeps, a lockout after more failures, a Mac without a
sensor.
