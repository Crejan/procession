# The Mac front ends

Two Mac apps from one Swift code base
([`mac-apps-from-atticus-behind-the-sockets`](../../doc/adr/mac-apps-from-atticus-behind-the-sockets.md)):
pledge's app is here, preserve's is not built. An app holds no rule and approves
nothing; it shows what a daemon says over its socket and asks it to change
things. Licence: `MIT OR Apache-2.0`, as the rest of procession
([`atticus-code-under-procession-licence`](../../doc/adr/atticus-code-under-procession-licence.md)).
Nothing of Atticus is in here, and no updater: a new release comes by the
package.

| Target | What | Needs |
|---|---|---|
| `SocketClient` | for both apps: the line transport of a Unix socket, JSON values, text from outside | Foundation |
| `AppFrame` | for both apps: components, the window with its side bar, the menu bar item | SwiftUI, a Mac |
| `PledgeModel` | pledge's side of `control.sock`: commands, events, the record, the session that keeps the state current | Foundation |
| `PledgeApp` (`pledge-app`) | pledge's app: keys, programs, delegations, the record | SwiftUI, a Mac |
| `FrontChecks` (`front-checks`) | the checks of what needs no Apple framework | Foundation |

## Build and check

In `mac/apps`, with a Swift 5.9 compiler or later:

```
swift build
cargo build -p p-ledge --bin pledge
swift run front-checks --pledge ../../target/debug/pledge
```

On Linux the two SwiftUI targets are not part of the package. The checks start a
`pledge serve` of the development form with directories of their own under
`TMPDIR`, whose path has to be short enough for a socket; without `--pledge`
those checks are skipped and the run says so.

The sweep's step `mac-apps` builds `front-checks` and what it needs and runs it
against the `pledge` of the checkout: in the full sweep, and with `--since` where
the apps or `pledge`'s side of `control.sock` changed. Without a Swift compiler it
says `SKIPPED`. The head of `ci/sweep/sweep.sh` names the paths and says how a
machine with no installed compiler gets one.

## What the Mac needs

- `swift` with SwiftPM, Swift 5.9 or later (`swift --version`).
- A macOS SDK of 13 or later that has SwiftUI and AppKit.

The release build takes both from Xcode, which `ci/package/build-mac.sh` needs
anyway. The hand check takes the `swift` that is selected on the Mac. Whether the
Command Line Tools alone compile the two SwiftUI targets is not known; where they
do not, Xcode has to be selected. The package has no dependency, so the build
fetches nothing.

## The bundle and the package

[`bundle.sh`](bundle.sh) makes `pledge.app` from the built program and
[`bundle/pledge.plist`](bundle/pledge.plist): identifier
`de.c-it-work.procession.pledge.app`, `LSMinimumSystemVersion` 13.0, nothing
else in it. The views and the frame are in the program only, so a change of their
source changes neither the bundle nor the package. `ci/package/package.sh` builds
it from the commit's files for a release on a Mac, `ci/package/sign-mac.sh` signs
it and puts it into the package, which installs it as `/Applications/pledge.app`
(`doc/mvp-install.md`, section 2).

preserve's app joins with its name in the lists of apps of `package.sh`,
`build-mac.sh`, `sign-mac.sh` and `crates/p-ledge/mac/package/uninstall.sh`, a
`bundle/preserve.plist`, a product `preserve-app`, and its own looks and
properties in the hand session.

## The hand check

`crates/p-ledge/mac/hand-test/app-run.sh`, from the root of the checkout on a
Mac, builds, runs `front-checks`, shows the app against a `pledge` of the
checkout and asks the person only what needs eyes. At a release candidate it is a
part of the one session (`ci/hand-test/session.sh`, whose `--list` names its two
properties and minutes). That a release's `pledge` lets the installed app in, and
not its program signed ad hoc, is a part of the package's hand check instead
(`crates/p-ledge/mac/hand-test/package-run.sh --phase app`, a third property).

## pledge's app

`swift run pledge-app [--socket-dir D]` on a Mac, macOS 13 or later. It finds
`control.sock` where `pledge` the command line finds it.

- It shows the keys, the programs that are admitted or blocked, the delegations
  and the record, and keeps them current by `events.subscribe`. Where pledge is
  not connected it shows nothing, not what it showed before.
- It can make a shared key, retire a key, admit, block or forget a program and
  withdraw a delegation. What widens something waits for pledge's own question.
  Setting pledge up, the other keys, starting an agent and the VPN stay with the
  command line.
- A release's pledge admits it only as `de.c-it-work.procession.pledge.app`,
  signed by pledge's team, with the hardened runtime and nothing that lets code
  in (`crates/p-ledge/SPEC.md`, section 7). Run unsigned, it works with a pledge
  of the development form only.
- Every string from outside is shown in the escaped form of `p-ermit`'s rule.
- It does not check who answers on `control.sock`, as the command line does not
  (below).

### Who answers on `control.sock`

A limit, accepted
([`pledges-front-ends-trust-whoever-answers-on-control-sock`](../../crates/p-ledge/adr/pledges-front-ends-trust-whoever-answers-on-control-sock.md)).
The app as built sends no one-time code: a setup is the command line's.

1. The command line and the app take whoever answers on `control.sock` for
   pledge; a program of the person's account can answer in its place. It can
   show them false state and swallow what only takes away (a block, a
   withdrawal, a retirement) while saying it was done; it cannot make pledge
   approve or sign. What pledge's own dialog and the key holder's prompt show
   is pledge's.
2. What the person hands on from what a front end shows is as safe as the
   person's account at that moment: the enrolment request of `pledge setup`
   and the one-time code it sends, a block of keys for an administrator, a
   public key line for a server or a forge, a fingerprint compared in person.
   A program of the account can put keys of its own in their place, by the
   socket, the terminal, the pasteboard or the file, and the site, the server
   or the forge takes them as the person's: outside key hardware and every
   presence check, until an administrator blocks them or the line is removed.
   Nothing done in pledge ends such a key. A fingerprint compared in person
   checks the way a request travelled, not the account it came from.
3. A front end that is to send a secret other than the code at setup, or a
   command whose reply leaves the machine other than those of point 2, is a
   question for the designer first.

**What the person hands on from what a front end shows** (point 2), besides the
enrolment request of a setup:

- **A public key line for a server or a forge**, as `pledge keys list` prints
  it and the app copies it. A key of the program's own in its place is a login
  as the person on that server until the line is removed there, and on a forge
  signatures shown as the person's. pledge never sees that key.
- **A block of the four lower keys for an administrator**, made with `pledge
  keys create` and printed by `pledge keys list`. No code and no tag covers
  it: what the site takes rests on how the administrator received it. A false
  block gives the program an approval, a delegation and a connection key under
  the person's name, outside key hardware.
- **A fingerprint compared in person**, as for preserve's bound key. It gives
  the program nothing beyond what the setup gives: the program that shows the
  fingerprint wrote the request too, so the two agree.

No check on the socket closes this: each of these passes through the person's
account on its way off the machine (the terminal, the pasteboard, a file, the
person's mail). The `IdentityAgent` line `pledge setup` prints also takes its
path from the answer; it stays on the machine, where such a program can write
`~/.ssh/config` itself (point 1).

**Not shown on a Mac.** The SwiftUI targets have never been compiled, and nothing
of this has run on a Mac: not the app, not its bundle, signature or place in the
package, not the hand check.
