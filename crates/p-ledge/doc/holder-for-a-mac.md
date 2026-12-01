# The key holder for a Mac: how it is built and what its tests show

*Explanation.*

`pledge-key-holder` is a program in Swift ([`../mac/`](../mac/)) that holds pledge's keys in the Secure Enclave and speaks
[the key holder protocol](holder-protocol.md) on its standard input and
output. It takes no argument and reads no setting and no environment variable.
`pledge serve` does not start it yet. What the keys are protected by is
[where the keys are on a Mac](keys-on-a-mac.md).

## Building

In `crates/p-ledge/mac`, with the Command Line Tools (no Xcode, no SwiftPM):

| Command | Makes |
|---|---|
| `make program TEAM_ID=...` | `mac/build/pledge-key-holder`, the real one, for a build signed by that team |
| `make fake` | `mac/build/pledge-key-holder-fake`, with software keys |
| `make drive` | `mac/build/pledge-key-holder-drive`, which speaks to a holder by hand |
| `make test` | the tests; builds the first two and starts neither |
| `make clean` | removes `mac/build/`, which holds everything that is built |

`TEAM_ID` is the ten characters in parentheses at the end of the signing
identity's name. The program is of use only once it is signed by that team,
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
| `mac/src/real/` | the Secure Enclave, the login keychain, the program's own signature |
| `mac/src/fake/` | what stands in for them |
| `mac/tools/drive/` | the tool for checks by hand |

The Makefile compiles `mac/src/real/` or `mac/src/fake/`, never both: which one a
program has is fixed when it is built.

**A context** is made inside a call, for one signature or one check, and
invalidated before the call returns, on every path. A thread of that call waits
for the deadline and for stop and invalidates it then; a yes that comes after
that is not taken.

**A key** is two items of the login keychain, each with an access list that
names this program and nobody else:

| Service | Secret |
|---|---|
| `pledge-key-holder.key` | the description: public blob, meta, protection, purpose |
| `pledge-key-holder.handle` | the SHA-256 of the description, and the handle |
| `pledge-key-holder.ended` | only for a key that can no longer sign: a mark |

The account of each is the SHA-256 of the public blob. Listing the keys reads
each description and each handle, and uses nothing of a handle it read: a key
whose handle is not there, is refused or is not the one stored with the key is
listed as ended, since it signs nothing. An access list keeps another program
from reading an item (K2). It does not keep it from deleting an item or from
putting another in its place (seen 2026-12-01). So a description counts for a signature
only if the handle's item vouches for it: without the handle nobody can make
one that does, and a key can sign under no other purpose, words or meta than
it was made with. A whole key put in by another program, with a handle of its
own, is not told apart: its public key is one the site does not know.

The keychain never shows a dialog for this program
(`SecKeychainSetUserInteractionAllowed`): what would need one is refused and
ends as failed.

## The fake

`pledge-key-holder-fake` has P-256 keys in software, made new at each start and
kept nowhere, and the keychain in memory. The last word of a prompt in square
brackets is what happens at it, for example `[cancel]`, `[hold]`, `[locked]`;
`mac/src/fake/FakeSigner.swift` has all of them. It models what was observed on a
Mac: the endings as pairs of domain and code, a prompt that has no end of its
own, a context that signs again unasked once it was answered, a handle that is
gone or refused.

**It is a check of** the protocol in both directions, the endings table, the
deadline and stop, the prompt's words, one context per signature, the layout of
the items, and that the signatures verify with `ssh-keygen`.

**It is no check of** the Secure Enclave, the prompt and what it shows, the
pairs the system really gives, the keychain and its access lists, the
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

From the root of the checkout, in zsh:

```sh
cd crates/p-ledge/mac
make clean && make drive
TEAM=...       # the ten characters in parentheses at the end of the identity's name
IDENTITY=...   # the 40 hex digits before that name in: security find-identity -v -p codesigning
HOLDER_ID=...  # the identifier to sign under, in reverse-DNS form, for example de.example.pledge-key-holder-try
H=$PWD/build/pledge-key-holder
D=$PWD/build/pledge-key-holder-drive
```

The second line builds the tool that speaks to a holder: one `swiftc` line.
The release's identifier for the holder is not fixed yet. An item is given
only to a build of the same team under the same identifier, so the keys of
this run are of use to this run only, and its last steps remove them.

### Builds that must refuse, and the signed one

| | Command | What to see |
|---|---|---|
| 1 | `make program TEAM_ID=$TEAM` | one `swiftc` line; three warnings, each for a keychain call deprecated in macOS 10.10; no error |
| 2 | `$D $H list` | `pledge-key-holder: this build makes and uses no key: it is not signed with the developer identity it was built for`, then `the holder ended (status 2)`; no dialog |
| 3 | `codesign --force --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| 4 | `$D $H list` | `this build makes and uses no key: it is signed without the hardened runtime`, status 2; no dialog |
| 5 | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` | as 3 |
| 6 | `codesign --verify --strict --verbose=2 $H` | `valid on disk` and `satisfies its Designated Requirement` |
| 7 | `codesign --display --verbose=4 $H` | `Identifier=` with the identifier, `flags=0x10000(runtime)`, `Authority=Developer ID Application:` with the identity's name, `TeamIdentifier=` with the team, a `Timestamp=` line |
| 8 | `codesign --display --entitlements - $H` | the `Executable=` line and nothing after it |

### The start, and a key that does not ask

| | Command | What to see |
|---|---|---|
| 9 | `$D $H list` | `version 1, asks: true` and nothing else; no dialog. **Stop** at `makes and uses no key` (a good build is refused, and the reason is the finding) and at `cannot start` |
| 10 | `$D $H create automatic` | `made`, the key's line `ecdsa-sha2-nistp256 AAAA...`, and `keychain account` with 64 hex digits; no prompt, no dialog |
| 11 | `$D $H create confirmed` | the same: making a key with presence asks nobody |
| 12 | `$D $H list` | both keys, numbered `0` and `1`: one `automatic, protection none`, one `confirmed, protection presence`, each with its line and its account. The four values below come from these lines |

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
anew from `0` (step 35).

| | Command | What to see |
|---|---|---|
| 13 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | the item's attributes, among them `"labl"<blob>="pledge key, automatic, handle"`; no dialog, no secret |
| 14 | `$D $H sign $A --times 3` | three times `done, a signature of` about 100 `bytes`, at once; no prompt, no dialog |
| 15 | `pgrep -fl pledge-key-holder` | nothing: no holder is left |

### The prompt

Touch nothing unless the step says so.

| | Command | What to see |
|---|---|---|
| 16 | `$D $H sign $C`, touch | the system's prompt for Touch ID. After the system's own first words (the earlier hand checks expected the program's name and `is trying to`) it says `pledge (approval): check the key holder by hand`: write down the whole text. Then `done, a signature of` about 100 `bytes`. **Stop** if no prompt comes and it says `failed, system:`: turning the keychain's dialogs off would then reach the prompt; write down domain and code |
| 17 | `$D $H sign $C --times 2`, touch twice | two prompts, one after the other. One prompt for both signatures is a finding |
| 18 | `$D $H sign $C`, **Use Password**, the login password | `done` |
| 19 | `$D $H sign $C`, **Cancel** | `declined` |
| 20 | `$D $H sign $C --timeout 5000` | the prompt goes away by itself; `after 5.0 s: closed at the deadline` |
| 21 | `$D $H sign $C --stop-after 3000` | `stop`, the prompt goes away, `after 3.0 s: closed by stop` |
| 22 | `$D $H sign $C --stop-after 0`, five times | `closed by stop`, with a prompt for a moment or with none. Seen 2026-12-01, fourteen times in a row: no prompt, and never `failed, system: com.apple.LocalAuthentication -10` (a stop that came between making the context and showing the prompt would give it). After that many stops in a row the next call can answer `cannot ask now` once (seen 3 seconds later), and the call after it prompts again: the system is still busy with the stopped rounds. It is no refusal |
| 23 | `sleep 8; $D $H sign $C`, lock the screen at once (Control-Command-Q), unlock after 20 seconds | `after 0.0 s: cannot ask now`, and no prompt waits behind the lock |
| 24 | `$D $H sign $C`, three times a finger that is not enrolled | after the third try the prompt asks for the password (seen 2026-12-01); **Cancel**: `declined`. The password would sign: user presence is Touch ID or the login password. `failed, notRecognised: com.apple.LocalAuthentication -1` was not seen for a key with user presence |
| 25 | `$D $H check`, touch | the prompt says `pledge (confirm): check the key holder by hand`; `done` |
| 26 | the four lines below, a touch at the second | `wrote` and the file's name, then `Good "file" signature for tester with ECDSA key SHA256:` and the key's fingerprint |
| 27 | optional: add a finger in System Settings, Touch ID & Password; then `$D $H sign $C`, touch | `done`: a key with user presence is not bound to the set of fingers. **To see:** `key ended` here, or at any step for a key whose handle nobody deleted, is `CryptoTokenKit` -3; the key is then listed with `ENDED` and has a third item, of the service `pledge-key-holder.ended` |

```sh
T=`mktemp -d`; echo 'first signed run' > $T/message
$D $H sshsig $C file $T/message
echo "tester $LINE" > $T/allowed
ssh-keygen -Y verify -f $T/allowed -I tester -n file -s $T/message.sig < $T/message
```

### Another program

`security` stands for any other program of the person.

| | Command | What to see |
|---|---|---|
| 28 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT -w` | the keychain's dialog asks for its password, for `security`: **Deny**. An error and no secret. That the dialog comes also shows that the holder turned dialogs off for itself only |
| 29 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | `password has been deleted.`, and no dialog (seen 2026-12-01): nothing stands against another program deleting an item. If nothing was deleted, go on at 35 |
| 30 | `$D $H list` | the automatic key, now with `ENDED` |
| 31 | `$D $H sign $A` | `key ended`, at once; never `done` |
| 32 | `security add-generic-password -s pledge-key-holder.handle -a $ACCOUNT -l planted -w planted` | no output: another program's item lies in the handle's place |
| 33 | `$D $H list`, then `$D $H sign $A` | the key with `ENDED`: the holder cannot read the planted item. The run of 2026-12-01 showed it without `ENDED`, which was the fault; with `ENDED` is not seen yet. Then `failed, system: NSOSStatusErrorDomain -25293` with the keychain's text (seen 2026-12-01), never `done`, and no dialog of the keychain (seen): one here would wait past every deadline |
| 34 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | `password has been deleted.` |

### Undo

| | Command | What to see |
|---|---|---|
| 35 | `$D $H list`, then `$D $H retire 0`, and both once more | each time the key numbered `0` in the list just printed goes: after a retire the key that is left is numbered anew, so `$A` and `$C` no longer hold (seen 2026-12-01: `no key of that number` for the old number). The confirmed key asks once more (`pledge (approval): check the key holder by hand`), touch: `done`. A key without presence, or one with `ENDED`: `done` at once |
| 36 | `$D $H list` | `version 1, asks: true` and nothing else |
| 37 | `security find-generic-password -s pledge-key-holder.key`, and the same with `pledge-key-holder.handle` and `pledge-key-holder.ended` | three times `The specified item could not be found in the keychain.` |
| 38 | only for what 37 still finds: set `LEFT_SERVICE` and `LEFT_ACCOUNT` to the `svce` and the `acct` it prints, then `security delete-generic-password -s $LEFT_SERVICE -a $LEFT_ACCOUNT` | `password has been deleted.`; then 37 again |
| 39 | `make clean; rm -r $T` | `build/`, with the signed program, is gone |

Not in this run: `pledge serve` starting the holder, a deadline that passes
while the Mac sleeps, a lockout after more failures, a Mac without a sensor.
