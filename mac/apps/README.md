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
  (the draft `pledges-front-ends-trust-whoever-answers-on-control-sock` in
  `crates/p-ledge/adr/`, proposed). What it shows is as good as that answer, a public key
  copied from it to a server too.

**Not shown on a Mac.** The SwiftUI targets have never been compiled, and nothing
of the package has run on a Mac. The app has no bundle, no signature and no place
in the package yet.
