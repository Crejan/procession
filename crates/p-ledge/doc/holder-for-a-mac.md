# The key holder for a Mac: how it is built and what its tests show

*Explanation.*

`pledge-key-holder` is a program in Swift ([`../mac/`](../mac/)) that holds pledge's keys in the Secure Enclave and speaks
[the key holder protocol](holder-protocol.md) over XPC. It is a `launchd`
service of the person's GUI session in an app-like bundle with a Developer ID
provisioning profile, and it keeps its items in the data protection keychain
([`../adr/mac-holder-binds-each-request-to-pledge.md`](../adr/mac-holder-binds-each-request-to-pledge.md)).
It takes one argument, `asking` or `automatic`, and reads no setting and no
environment variable. It takes no socket: a pledge that starts a holder as its
child (`key_holder` in `config.json`) cannot use it. pledge reaches it through
its two services, with `key_holder_service` (`../SPEC.md` section 8; built,
not shown). For checks by hand `pledge-key-holder-drive` does what pledge does. The hand check
of an approval through pledge itself is
[the first approval on a Mac](first-approval-on-a-mac.md).
What the keys are protected by is [where the keys are on a Mac](keys-on-a-mac.md).
The release's package puts the holder in `/usr/local/libexec/pledge`, signed under
`de.c-it-work.procession.pledge.holder` with the release's profile, and loads its two
services; the `pledge` of a release has that holder built in and takes no other
(`../SPEC.md` section 8, "The package's form"; the hand check is
[the package on a Mac](package-on-a-mac.md)).

## Building

In `crates/p-ledge/mac`, with the Command Line Tools (no Xcode, no SwiftPM):

| Command | Makes |
|---|---|
| `make program TEAM_ID=... CALLER_ID=... PROFILE=...` | `mac/build/pledge-key-holder.app`, the real one in its bundle with the profile in it, and `mac/build/pledge-key-holder.entitlements`, for a build signed by that team under the holder identifier (`HOLDER_ID=...`; `CALLER_ID.holder` where it is not given), which answers the program of that team signed under `CALLER_ID` |
| `make release-agents HOLDER_ID=... INSTALLED_PROGRAM=...` | for the package (`ci/package/package.sh`): `mac/build/release/HOLDER_ID.asking.plist` and `.automatic.plist`, the same property lists with the program where the package installs it and no log file |
| `make agent HOLDER_ID=...` | for a check by hand: the property lists of its two launch agents, `mac/build/HOLDER_ID.asking.plist` and `mac/build/HOLDER_ID.automatic.plist`, and `mac/build/get-task-allow.plist` |
| `make fake` | `mac/build/pledge-key-holder-fake`, with software keys |
| `make drive TEAM_ID=... HOLDER_ID=...` | `mac/build/pledge-key-holder-drive`, which speaks to that team's holder by hand |
| `make test` | the tests; builds the real program for no team (`mac/build/pledge-key-holder-no-team`), the tool for no holder and the program with the fake, and starts none of them |
| `make clean` | removes `mac/build/`, which holds everything that is built |

The values:

- `TEAM_ID` is the ten characters in parentheses at the end of the signing
  identity's name.
- `CALLER_ID` is the code signing identifier pledge is signed under. `make
  program` refuses without it, so that no build of the real holder answers any
  caller.
- The holder identifier, `HOLDER_ID`, is what the holder is signed under: its
  bundle identifier, the App ID of its profile, the names of its two services
  (`HOLDER_ID.asking`, `HOLDER_ID.automatic`) and, after the team, its keychain
  access group.
- `PROFILE` is the full path of the Developer ID provisioning profile for the
  explicit App ID of the holder identifier. The operator makes the App ID and
  the profile in the team's developer account. `make program` refuses without
  a readable file and copies its bytes into the bundle. A new release whose
  signing certificate was renewed embeds a profile made for that certificate;
  it needs no new setup (the ADR, "A new build of the holder"; read, not
  shown).

The program is of use only once the bundle is signed by that team with the
hardened runtime and exactly the three entitlements of
`mac/build/pledge-key-holder.entitlements`:
`com.apple.application-identifier` and the one group of
`keychain-access-groups`, both the team, a dot and the holder identifier, and
`com.apple.developer.team-identifier`, the team. It reads its own signature at
its start; any other build says why and ends with status 2 before it registers
a service or touches the keychain. Nothing here signs, and nothing here loads
a launch agent.

## How it is made

| File | What |
|---|---|
| `mac/src/Wire.swift`, `mac/src/Messages.swift` | the bytes of the protocol, both ways, and the one frame of a message |
| `mac/src/Endings.swift` | the one table of error domain and code, and the ending each pair has |
| `mac/src/Words.swift` | the fixed words and what fits after them |
| `mac/src/Call.swift`, `mac/src/Desk.swift` | one call at a time in the process, stop, the deadline, the end of a connection |
| `mac/src/Service.swift` | what happens to each connection of the service, and the argument |
| `mac/src/PeerRequirement.swift` | the requirement on pledge, and the one on the holder |
| `mac/src/Holder.swift` | the operations, on a signer and a store |
| `mac/src/Signer.swift` | the signer's protocol, the handle, the public blob and the signature blob |
| `mac/src/KeyStore.swift` | the keychain's protocol, and what lies in which item |
| `mac/src/BuildSignature.swift` | what the program must be signed with |
| `mac/src/Log.swift` | the lines of diagnosis |
| `mac/src/real/` | the Secure Enclave, the data protection keychain, the program's own signature, XPC and the unified log |
| `mac/src/fake/` | what stands in for the keys and the keychain, and the socket of a holder started as a child |
| `mac/service/` | the templates of `Info.plist`, of the entitlements and of a launch agent's property list, and `get-task-allow.plist` for the hand test |
| `mac/tools/drive/` | the tool for checks by hand |

The Makefile compiles `mac/src/real/` or `mac/src/fake/`, never both: which one a
program has is fixed when it is built.

**A context** is made inside a call, for one signature or one check, and
invalidated before the call returns, on every path. A thread of that call waits
for the deadline and for stop and invalidates it then; a yes that comes after
that is not taken.

**A key** is two items of the data protection keychain, in the holder's access
group, after first unlock, this device only, and never synchronised. Beside
them the holder keeps one item with a secret of its own:

| Service | Secret |
|---|---|
| `pledge-key-holder.secret` | the holder's own secret: 32 random bytes from the system. One item, of the account `own` |
| `pledge-key-holder.key` | the description (public blob, meta, protection, purpose) and a tag over it |
| `pledge-key-holder.handle` | the description once more, the handle, and a tag over both |
| `pledge-key-holder.ended` | only for a key that can no longer sign: a mark |

The account of a key's items is the SHA-256 of its public blob. The group keeps
the items from every program the system does not let into it: such a program
can neither read, change nor delete one, nor add one there (experiment E7 on
the operator's Mac, 2026-12-04, with the spike's programs, not this build). A
program that the team's identity signs with the holder's profile and
entitlements is let in, under any identifier (E9). The holder tells its own
items by a tag all the same
([`../adr/mac-holder-tags-its-own-keys.md`](../adr/mac-holder-tags-its-own-keys.md)):

- **The secret** is made with the first key, in the same call, and deleted
  with the last. It is read at the start of a call and let go at its end, as
  a handle is; it is never printed and never written anywhere else.
- **A tag** is HMAC-SHA-256 with the secret, over a word for the kind of item
  and what the item holds. A program outside the group cannot read the secret,
  so it cannot make a good tag.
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

What the tag does not keep out: a program that is in the group reads the
secret and can make good tags (attack 6 of
[where the keys are on a Mac](keys-on-a-mac.md)).

The data protection keychain has no access list and asks the person nothing.
The holder never opens the file-based login keychain: what an earlier build of
it left there it neither reads, moves nor deletes ("A Mac whose earlier build
made keys", below).

## Who it answers

The decision is the accepted ADR
[`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md).
It is **built, not shown**: this build has not run on a Mac. The spike that
went before it ran on the operator's Mac on 2026-12-04 (the ADR, "What the
operator's Mac showed"; its code is at procession `86fcd04`).

- **Before anything of a connection is delivered** the holder sets this
  requirement on it, with the team and `CALLER_ID` it was built with: `anchor
  apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists
  and certificate leaf[subject.OU] = "<team>" and identifier "<CALLER_ID>" and
  !(entitlement["com.apple.security.get-task-allow"] exists) and
  !(entitlement["com.apple.security.cs.disable-library-validation"] exists) and
  !(entitlement["com.apple.security.cs.allow-dyld-environment-variables"] exists)`.
  XPC checks what is sent against it, by the token the kernel put on the
  message when it was sent: a request sent before its sender became pledge by
  `exec` was refused (spike step 5).
- **What does not satisfy it is not delivered.** The holder cancels that
  connection and writes `the caller is not allowed: it does not satisfy
  pledge's requirement`. It does not end, so a refused program cannot end
  pledge's connection. A refused caller never reaches the keychain.
- **Beside XPC** the holder looks at the effective user of the other end: any
  but its own is cancelled, `the caller is not allowed: it runs as another
  user`.
- **A connection that passes** gets one line, `serving a caller that passed as
  pledge`. One call is pending at a time in the process. While one is, only the
  stop of its own connection is taken; any other message cancels the
  connection it came on. So does a message that is not a dictionary with the
  one data value `frame` holding exactly one frame, or that the protocol does
  not take: `a connection is cancelled: it sent what the protocol does not
  take`. A connection that ends before a message of it came: `a connection
  ended before its first message`.
- **When the last connection it served ends**, a pending prompt of it closes
  and the holder ends with status 0; `launchd` starts it again at the next
  message.
- **The lines of diagnosis** go to standard error, which the agent's property
  list puts in a file, and to the unified log (subsystem: the holder
  identifier). None holds a key, a handle, a signature or the words of a
  prompt.
- **The limit**: the requirement language has no term for the hardened runtime
  (spike step 7), so a pledge of the team signed without it is answered (the
  ADR, Q1 a; step H below). The requirement does not ask for notarization.

There is no list and no way to add a caller. The other way round, the test
tool, in pledge's place, sets pledge's requirement on the holder: the team and
the holder identifier (the ADR, "pledge's side").

## The fake

`pledge-key-holder-fake` has P-256 keys in software, made new at each start and
kept nowhere, and the keychain in memory. It takes no argument and is started
as a child: its standard input is a listening socket, it accepts one
connection there ([the protocol](holder-protocol.md), section 2), and it
answers any caller. The last word of a prompt in square brackets is what
happens at it, for example `[cancel]`, `[hold]`, `[locked]`;
`mac/src/fake/FakeSigner.swift` has all of them. It models what was observed on a
Mac: the endings as pairs of domain and code, a prompt that has no end of its
own, a context that signs again unasked once it was answered, a handle that is
gone or refused. Its keychain takes what a test puts into it, so the tests
model the items a program in the group could put there: a good tag, none, a
wrong one, the secret gone or replaced, and a whole planted key that the
holder can read.

pledge's check on that socket that the listener is its own process
(`LOCAL_PEERPID`, before the child is started) agrees with Apple's published
source of the kernel (`bsd/kern/uipc_socket2.c`: the new end takes the
listener's last user) and was not run on a Mac.

**It is a check of** the protocol in both directions; the one accepted
connection of the socket; what the service does with its connections, against
stand-ins for XPC's events (a refused one, another user, a message that is not
one frame, one call pending, the end with the last one); the text of the two
requirements; the judgement of a build's signature; the endings table, the
deadline and stop, the prompt's words, one context per signature, the layout of
the items and their tags; and that the signatures verify with `ssh-keygen`.
Some of the real holder's rules are checked by reading its sources: that the
requirement is set before a connection is resumed, and that every item is
made and looked for in the data protection keychain under the group.

**It is no check of** XPC and what it does with the requirement, `launchd`, the
bundle and its profile, the data protection keychain and its group, the Secure
Enclave, the prompt and what it shows, the pairs the system really gives, the
signature and the hardened runtime of a build. Only a signed build on a Mac,
started by a person, shows those.

`cargo test -p p-ledge` drives the fake with pledge's own client where
`mac/build/pledge-key-holder-fake` is built and not older than its sources;
otherwise those tests say `SKIPPED`, and fail under
`PLEDGE_REQUIRE_SWIFT_HOLDER=1`.

## The first signed run

A hand check for the owner, on their own Mac, in a terminal of the logged-in
session (not over `ssh`, where the GUI session's services are not reached),
with the network up (the signature takes a timestamp). It is the first time
this build starts, makes a key and shows a prompt. It is valid for the commit
it ran on: record the date, `git rev-parse HEAD`, `sw_vers` and what each step
showed. Where a step shows something else than it says, write down the whole
line and go on, unless the step says stop. A step marked **to see** has no
known answer. What is marked "seen 2026-12-01" was seen of the build of that
day, which was started over a socket and kept its items in the login keychain.
A step that builds, signs or loads something also says stop where it fails:
nothing after it could run.

The operator's run is
[one script](first-approval-on-a-mac.md#the-run-as-one-script), which runs
these steps and then those of the first approval on a Mac and writes one record;
this page says what each step runs and shows.

Each call of the tool is one connection: `launchd` starts the holder at its
first message, and the holder ends when the last connection it served ends;
a connection it refused, or one that ended before its first message, does not
end it (step K). The keys the tool
makes carry the description `made by hand with pledge-key-holder-drive`, and it
retires no other key. The tool never waits without an end: where no reply to
the version comes, it says `no version reply within 10 s`.

**The keychain and `codesign`.** Before `codesign` uses the identity's key the
keychain may ask for its password, or may not: it did not in the run of
2026-12-04 (the ADR, "The identity's key and `codesign`"). Where it asks:
**Allow**, never Always Allow. Where it does not, write `no prompt` in the
record. No step depends on which of the two happens: `codesign` prints the same
either way. At no step may the keychain show a dialog for the holder.

A Mac on which an earlier build of the holder made keys does the section
"A Mac whose earlier build made keys", below, first.

### Before the run

[What is made once in the developer account and what the Mac needs](first-approval-on-a-mac.md#before-the-run):
the App ID and the Developer ID profile for `$CALLER_ID.holder`, with the
`CALLER_ID` chosen once for every hand check.

### The values, the tool and the agent's property list

From the root of the checkout, in zsh. The four `...` are the owner's;
everything else is set from them:

```sh
cd crates/p-ledge/mac
TEAM=...       # the ten characters in parentheses at the end of the identity's name
IDENTITY=...   # the 40 hex digits before that name in: security find-identity -v -p codesigning
CALLER_ID=...  # the identifier chosen once for hand checks (Before the run)
PROFILE=...    # the full path of the profile downloaded for the App ID $CALLER_ID.holder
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

The `make` line prints one `swiftc` line, which builds the tool, and `wrote`
with the names of the two property lists and of `get-task-allow.plist`. `$D`
stays unsigned; `$S` is its copy, which step B signs under `CALLER_ID`, so that
to the holder of this run it is pledge. The release's identifiers for the
holder and for pledge are not fixed yet. An item is given only to a holder of
the same team and holder identifier, so the keys of this run never reach a
person's keys, and its last steps remove them.

### Builds that must refuse, and the signed one

The agent is loaded after step 1, since the holders of steps 2 and 4 say why
they refuse only once `launchd` starts them.

| | Command | What to see |
|---|---|---|
| 0 | `make program TEAM_ID=$TEAM` | `make` stops: `CALLER_ID is required` |
| 0a | `make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID` | `make` stops: `PROFILE is required: the provisioning profile, a readable file` |
| 1 | `make program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID PROFILE=$PROFILE` | one `swiftc` line, then `wrote build/pledge-key-holder.app and build/pledge-key-holder.entitlements`; no error. **To see:** whether the compiler warns |
| 1a | `launchctl bootstrap gui/$(id -u) $PWD/build/$HOLDER_ID.asking.plist` | no output |
| 2 | `$D list`, then `tail -n 1 $LOG` | the holder is not signed by the team: the tool says `the holder closed the connection before the version reply`; the log's line is `pledge-key-holder: this build makes and uses no key: it is not signed with the developer identity it was built for`. **To see:** the tool may say `no version reply within 10 s` instead, the line may stand more than once, and where the system does not start this build the log gains nothing |
| 3 | `codesign --force --timestamp --entitlements $HENT --sign $IDENTITY $HAPP`, then `launchctl kill SIGTERM $AGENT` only if `pgrep -fl "^$H"` shows a holder | `replacing existing signature` after the path, with the keychain's prompt before it or `no prompt` |
| 4 | `$D list`, then `tail -n 1 $LOG` | as 2, with the line `this build makes and uses no key: it is signed without the hardened runtime` |
| 5 | `codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP`, then `launchctl kill SIGTERM $AGENT` only if `pgrep -fl "^$H"` shows a holder | as 3 |
| 6 | `codesign --verify --strict --verbose=2 $HAPP` | `valid on disk` and `satisfies its Designated Requirement` |
| 7 | `codesign --display --verbose=4 $HAPP` | `Identifier=` with the holder identifier, `flags=0x10000(runtime)`, `Authority=Developer ID Application:` with the identity's name, `TeamIdentifier=` with the team, a `Timestamp=` line |
| 8 | `codesign --display --entitlements - $HAPP` | the `Executable=` line and exactly three entitlements: `com.apple.application-identifier` and the one entry of `keychain-access-groups`, both the team, a dot and the holder identifier, and `com.apple.developer.team-identifier`, the team |

### Who the holder answers

The hand test of the ADR
[`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md):
the evidence before the check of a caller is trusted. These steps make no key
and need none: a refused caller never reaches the keychain. No prompt of the
system comes in them. Where B, F, G, I or J brings no prompt of the keychain,
the record says `no prompt` and the step is judged by its other words.

| | Command | What to see |
|---|---|---|
| A | `launchctl print $AGENT` (the agent is loaded since step 1a) | among its lines `state = not running` and `program = ` with the path of `$H`. If it says `state = running`: `launchctl kill SIGTERM $AGENT`, and once more |
| B | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | `replacing existing signature` after the path, with the keychain's prompt before it or `no prompt` |
| C | `$D list`, then `tail -n 2 $LOG` | the unsigned tool: `the holder closed the connection before the version reply`. In the log: `pledge-key-holder: the caller is not allowed: it does not satisfy pledge's requirement` |
| D | `$S list`, then `tail -n 1 $LOG` | the signed tool: `version 1, asks: true` and nothing else. In the log: `serving a caller that passed as pledge`. **Stop** if C or D shows otherwise |
| E | `launchctl kickstart $AGENT; launchctl kill SIGSTOP $AGENT; $D --exec-after-send $S list & sleep 3; launchctl kill SIGCONT $AGENT; wait; sleep 1; tail -n 3 $LOG` | **the test.** The holder is started and stopped; the unsigned tool sends its request and becomes the signed tool by `exec`, which waits 10 seconds; only then the holder goes on and reads the request, while the process that sent it runs the signed tool. On the terminal: a job number, `sent as the unsigned tool; becoming the signed one by exec`, `waiting 10 s, sending nothing`, and the job's `done` line. In the log: `the caller is not allowed: it does not satisfy pledge's requirement`, and no `serving` line after the one of D. **Stop** and write down every line if the log says `serving a caller that passed as pledge`: XPC does not check the message by the token it was sent with, and the check is not trusted. If the log shows neither line, only `a connection ended before its first message`, the request did not survive the `exec`: write it down; the step then shows nothing either way, and the spike's step 5 is what stands |
| F | `codesign --force --options runtime --timestamp --identifier $CALLER_ID.other --sign $IDENTITY $S`, then `$S list`, then `tail -n 1 $LOG` | `replacing existing signature` as B, then as C: the right team under another identifier is not pledge |
| G | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --entitlements $PWD/build/get-task-allow.plist --sign $IDENTITY $S`, then `$S list`, then `tail -n 1 $LOG` | as F: pledge's identifier with `get-task-allow` is refused |
| H | `codesign --force --timestamp --identifier $CALLER_ID --sign $IDENTITY $S`, then `$S list` | `replacing existing signature`, then `version 1, asks: true`: the known limit, a pledge signed without the hardened runtime is answered; write it down |
| I | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $S` | as B. `$S`, signed so, is the tool of every later step |
| J | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID.other --entitlements $HENT --sign $IDENTITY $HAPP`, then `launchctl kill SIGTERM $AGENT; sleep 1; $S list` | the keychain's prompt as B, or none; then `replacing existing signature`. The system starts the bundle although its identifier is not its profile's (E9), and the holder refuses its own signature, whose entitlements name `$HOLDER_ID`: new in `$LOG`, one or more lines `pledge-key-holder: this build makes and uses no key: ` with the reason, and no `serving a caller that passed as pledge`. The tool says `the holder closed the connection before the version reply`, or `no version reply within 10 s`; never `version 1`. Write down which, and how many lines `$LOG` gained. If nothing is new in `$LOG`, the system did not start the bundle: write that down; pledge does not take it either way. If the tool says `version 1`, write down every line: the holder's check of its own signature did not hold. This row shows the holder's check of itself, not pledge's check of the holder, which rests on the spike's step 8. Then `codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP` (step 5 of the first signed run) and, if `pgrep -fl "^$H"` shows one running, `launchctl kill SIGTERM $AGENT` |
| K | `sleep 2; pgrep -fl "^$H"` | nothing, or a holder that no connection it served started: such a holder does not end ("Who it answers", and the ADR's "A refusal"). Seen 2026-12-06: one with the argument `asking`. **To see:** what started it. If one shows, write down `launchctl print $AGENT` and the lines `$LOG` gained since step J, then `launchctl kill SIGTERM $AGENT`. A line `serving a caller that passed as pledge` among them is a finding: no caller was served after D. The pattern names this run's own program `$H`: a holder of the installed package (its program lies under `/usr/local/libexec/pledge`) or of another checkout is not shown, and no step here ends it |

The lines row J speaks of are read with `tail -n 5 $LOG`. pledge's own check
of a holder under another identifier is shown by no step here.

**A Stop at D or E ends the run**: no key is made on a build whose check of its
caller failed. Then only: `launchctl bootout $AGENT`, `pgrep -fl "^$H"` (nothing), `make clean`, and every line of the step goes to
the mayor.

### The start, and a key that does not ask

| | Command | What to see |
|---|---|---|
| 9 | `$S list` | `version 1, asks: true` and nothing else; no dialog. **Stop** at `the holder closed the connection before the version reply` or `no version reply` (the log's last lines say why) |
| 10 | `$S create automatic` | `made`, the key's line `ecdsa-sha2-nistp256 AAAA...`, and `keychain account` with 64 hex digits; no prompt, no dialog |
| 11 | `$S create confirmed` | the same: making a key with presence asks nobody |
| 12 | `$S list` | both keys, numbered `0` and `1`: one `automatic, protection none`, one `confirmed, protection presence`, each with its line and its account. The four values below come from these lines. **Stop** if the list does not show these two |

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
| 13 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT`, then `security find-generic-password -s pledge-key-holder.secret -a own` | twice `The specified item could not be found in the keychain.`: `security` reaches the login keychain, and nothing the holder made lies there |
| 14 | `$S sign $A --times 3` | three times `done, a signature of` about 100 `bytes`, at once; no prompt, no dialog |
| 15 | `pgrep -fl "^$H"` | nothing: no holder is left |

### The prompt

Touch nothing unless the step says so.

| | Command | What to see |
|---|---|---|
| 16 | `$S sign $C`, touch | the system's prompt for Touch ID. After the system's own first words it says `pledge (approval): check the key holder by hand`: write down the whole text. Then `done, a signature of` about 100 `bytes`. **Stop** if no prompt comes and it says `failed, system:`: write down domain and code |
| 17 | `$S sign $C --times 2`, touch twice | two prompts, one after the other. One prompt for both signatures is a finding |
| 18 | `$S sign $C`, **Use Password**, the login password | `done` |
| 19 | `$S sign $C`, **Cancel** | `declined` |
| 20 | `$S sign $C --timeout 5000` | the prompt goes away by itself; `closed at the deadline`, after 5.0 s or more and below 6.0 s |
| 21 | `$S sign $C --stop-after 3000` | `stop`, the prompt goes away, `closed by stop`, after 3.0 s or more and below 4.0 s (seen 2026-12-06: 3.2 s). The tool's time runs from its request to the reply, so it holds the closing of the prompt after the stop |
| 22 | `$S sign $C --stop-after 0`, five times | `closed by stop`, with a prompt for a moment or with none. Seen 2026-12-01, fourteen times in a row: no prompt, and never `failed, system: com.apple.LocalAuthentication -10` (a stop that came between making the context and showing the prompt would give it). After that many stops in a row the next call can answer `cannot ask now` once (seen 3 seconds later), and the call after it prompts again: the system is still busy with the stopped rounds. It is no refusal |
| 23 | `sleep 8; $S sign $C`, lock the screen at once (Control-Command-Q), unlock after 20 seconds | `after 0.0 s: cannot ask now`, and no prompt waits behind the lock |
| 24 | `$S sign $C`, three times a finger that is not enrolled | after the third try the prompt asks for the password (seen 2026-12-01); **Cancel**: `declined`. The password would sign: user presence is Touch ID or the login password. `failed, notRecognised: com.apple.LocalAuthentication -1` was not seen for a key with user presence |
| 25 | `$S check`, touch | the prompt says `pledge (confirm): check the key holder by hand`; `done` |
| 26 | the four lines below, a touch at the second | `wrote` and the file's name, then `Good "file" signature for tester with ECDSA key SHA256:` and the key's fingerprint |
| 27 | optional: add a finger in System Settings, Touch ID & Password; then `$S sign $C`, touch | `done`: a key with user presence is not bound to the set of fingers. **To see:** `key ended` here, or at any step for a key whose handle nobody deleted, is `CryptoTokenKit` -3; the key is then listed with `ENDED` and has a third item, of the service `pledge-key-holder.ended` |

```sh
T=`mktemp -d`; echo 'first signed run' > $T/message
$S sshsig $C file $T/message
echo "tester $LINE" > $T/allowed
ssh-keygen -Y verify -f $T/allowed -I tester -n file -s $T/message.sig < $T/message
```

### Another program

`security` stands for any other program of the person that is not in the
holder's group. It cannot name a group, and its lines reach the login keychain
alone: these steps show that they do not reach the holder's items. That a
program without the group is refused the read, the change, the delete and the
add in the group itself was seen with the spike's programs (experiment E7,
2026-12-04).

| | Command | What to see |
|---|---|---|
| 28 | `security find-generic-password -s pledge-key-holder.handle -a $ACCOUNT -w` | `The specified item could not be found in the keychain.`; no dialog, no secret. Seen 2026-12-06: the item was not found, and a dialog came whose text is not recorded. Where one comes, write down its whole text and the program and the keychain it names |
| 29 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | the same: nothing was deleted. **Stop** if it says `password has been deleted.` |
| 30 | `$S list` | both keys, neither with `ENDED` |
| 31 | `$S sign $A` | `done, a signature of` about 100 `bytes` |
| 32 | `security add-generic-password -s pledge-key-holder.handle -a $ACCOUNT -l planted -w planted` | no output: an item of the same names, in the login keychain |
| 33 | `$S list`, then `$S sign $A` | as 30 and 31: the holder never reads the login keychain |
| 34 | `security delete-generic-password -s pledge-key-holder.handle -a $ACCOUNT` | `password has been deleted.` (the item of step 32) |

### A planted key

A whole key of another program's making, readable by any program: a
description and a handle that read as the holder's own do, with 32 zero bytes
where the holder's tag would stand. The three values are fixed, and a test with
the fake checks that only the tag stands between them and a key, were they in
the holder's keychain. `security` can put them into the login keychain only.

```sh
PLANTED=7ab64cb2bfcd77995e0aeb68ac90b34e8e594c1e923242a4ba75aa75747ad4e4
PLANTED_KEY=020000008201000000680000001365636473612d736861322d6e69737470323536000000086e697374703235360000004104111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111110000000f706c616e7465642062792068616e640004000000200000000000000000000000000000000000000000000000000000000000000000
PLANTED_HANDLE=020000008201000000680000001365636473612d736861322d6e69737470323536000000086e697374703235360000004104111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111110000000f706c616e7465642062792068616e640004000000202222222222222222222222222222222222222222222222222222222222222222000000200000000000000000000000000000000000000000000000000000000000000000
```

| | Command | What to see |
|---|---|---|
| 35 | `security add-generic-password -s pledge-key-holder.key -a $PLANTED -l planted -X $PLANTED_KEY -A` | no output: a description that any program can read |
| 36 | `security add-generic-password -s pledge-key-holder.handle -a $PLANTED -l planted -X $PLANTED_HANDLE -A` | no output: with it a whole key lies in the login keychain |
| 37 | `$S list` | the two keys of step 12 and no third; no dialog, no error. **Stop** if a third key is listed with the description `planted by hand`: the holder reads the login keychain |
| 38 | `$S sign 2` | `no key of that number`: the tool takes a key by its number in the list. That a signature naming a planted key is refused is shown by the tests with the fake |
| 39 | `security find-generic-password -s pledge-key-holder.key -a $PLANTED`, then `security delete-generic-password -s pledge-key-holder.key -a $PLANTED`, then `security delete-generic-password -s pledge-key-holder.handle -a $PLANTED` | the item's attributes, among them its label: a line that ends in `<blob>="planted"` (macOS 27.2.1 prints it as `0x00000007 <blob>="planted"`, seen 2026-12-06; the account is `$PLANTED`, so no other line ends so). Then twice `password has been deleted.` |

### Undo

| | Command | What to see |
|---|---|---|
| 40 | `$S list`, then `$S retire 0`, and both once more | each time the key numbered `0` in the list just printed goes: after a retire the key that is left is numbered anew, so `$A` and `$C` no longer hold (seen 2026-12-01). The confirmed key asks once more (`pledge (approval): check the key holder by hand`), touch: `done`. A key without presence, or one with `ENDED`: `done` at once |
| 41 | `$S list` | `version 1, asks: true` and nothing else: no key is left. The holder's secret goes with its last key (shown by the tests with the fake; `security` cannot look into the group). **Stop** if a key is still listed: the first approval is not begun over a key of this run, and the tool that retires it has to stay in `build/` |
| 44 | `launchctl bootout $AGENT` | no output |
| 45 | `launchctl print $AGENT`, then `pgrep -fl "^$H"` | the service is not found; then nothing |
| 46 | `make clean; rm -r $T` | `build/`, with the signed programs, is gone |

Steps 42 and 43 are those of the next section.

Not in this run: pledge reaching the service (that is
[the first approval on a Mac](first-approval-on-a-mac.md)), the agent for the
automatic keys, which runs the same program, a deadline that passes while the
Mac sleeps, a lockout after more failures, a Mac without a sensor.

## A Mac whose earlier build made keys

An earlier build of the holder kept its items in the login keychain. This one
moves none of them and reads none (the ADR, QM a): such a Mac is set up again,
with new keys, which are approved again. The person removes the old items, once.
The lines below reach the login keychain alone, so they cannot touch an item of
this build, though the names are the same.

| | Command | What to see |
|---|---|---|
| 42 | `security find-generic-password -s pledge-key-holder.key`, and the same with `pledge-key-holder.handle`, `pledge-key-holder.ended` and `pledge-key-holder.secret` | done when all four say `The specified item could not be found in the keychain.` Otherwise an item's attributes, among them the lines `"svce"` and `"acct"` |
| 43 | only for what 42 still finds: set `LEFT_SERVICE` and `LEFT_ACCOUNT` to the `svce` and the `acct` it prints, then `security delete-generic-password -s $LEFT_SERVICE -a $LEFT_ACCOUNT` | `password has been deleted.`; then 42 again, until it finds nothing |

Then the new setup: the keys are made anew with the new holder, and what an
administrator holds of the old public keys is replaced (`../SPEC.md`, a lost or
replaced machine).
