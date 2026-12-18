# The Mac front ends

Two Mac apps from one Swift code base, written new
([`mac-apps-written-new-without-atticus`](../../doc/adr/mac-apps-written-new-without-atticus.md)):
pledge's and preserve's. An app holds no rule and approves nothing; it shows what
a daemon says over its socket and asks it to change things. Licence:
`MIT OR Apache-2.0`, as the rest of procession. Nothing of Atticus is in here,
and no updater: a new release comes by the package.

| Target | What | Needs |
|---|---|---|
| `SocketClient` | for both apps: the line transport of a Unix socket, JSON values, text from outside, text a daemon has escaped | Foundation |
| `AppFrame` | for both apps: components, the window with its side bar, the menu bar item | SwiftUI, a Mac |
| `PledgeModel` | pledge's side of `control.sock`: commands, events, the record, the session that keeps the state current | Foundation |
| `PledgeApp` (`pledge-app`) | pledge's app: keys, the VPN, programs, delegations, the record | SwiftUI, a Mac |
| `PreserveModel` | preserve's side of its socket: state and events, jobs, reading and restore, and what the setup asks of pledge | Foundation |
| `PreserveApp` (`preserve-app`) | preserve's app: backup, what is backed up, snapshots, jobs, repository, setup | SwiftUI, a Mac |
| `FrontChecks` (`front-checks`) | the checks of what needs no Apple framework | Foundation |

## Build and check

In `mac/apps`, with a Swift 5.9 compiler or later:

```
swift build
cargo build -p p-ledge --bin pledge
cargo build -p p-reserve --features engine-rustic --bin preserve
swift run front-checks --pledge ../../target/debug/pledge --preserve ../../target/debug/preserve
```

On Linux the SwiftUI targets are not part of the package. The checks start a
`pledge serve` of the development form and a `preserve serve` over a repository of
their own, with directories under `TMPDIR`, whose path has to be short enough for
a socket; without `--pledge` or `--preserve` those checks are skipped and the run
says so. On a Mac the checks against `preserve` are skipped in any case: a Mac's
preserve takes no local target.

The sweep's step `mac-apps` builds `front-checks` and what it needs and runs it
against the programs of the checkout: in the full sweep, and with `--since` where
the apps, `pledge`'s side of `control.sock` or `preserve`'s socket changed.
Without a Swift compiler it says `SKIPPED`. The head of `ci/sweep/sweep.sh` names
the paths and says how a machine with no installed compiler gets one.

## What the Mac needs

- `swift` with SwiftPM, Swift 5.9 or later (`swift --version`).
- A macOS SDK of 13 or later that has SwiftUI and AppKit.

The release build takes both from Xcode, which `ci/package/build-mac.sh` needs
anyway. The hand check takes the `swift` that is selected on the Mac. Whether the
Command Line Tools alone compile the SwiftUI targets is not known; where they
do not, Xcode has to be selected. The package has no dependency, so the build
fetches nothing.

## The bundle and the package

[`bundle.sh`](bundle.sh) makes `pledge.app` or `preserve.app` from the built
program and [`bundle/pledge.plist`](bundle/pledge.plist) or
[`bundle/preserve.plist`](bundle/preserve.plist): identifier
`de.c-it-work.procession.pledge.app` or `de.c-it-work.procession.preserve.app`,
`CFBundleIconFile` the app's name, `LSMinimumSystemVersion` 13.0, nothing else in it.
The bundle holds the Info.plist, the program and the icon
(`Contents/Resources/pledge.icns`, `preserve.icns`). The views and the frame are in
the program only, so a change of their source changes neither the bundle nor the
package. `ci/package/package.sh` builds both from the commit's files for a release
on a Mac, `ci/package/sign-mac.sh` signs them and puts them into the package,
which installs them as `/Applications/pledge.app` and `/Applications/preserve.app`
(`doc/mvp-install.md`, section 2).

## The icons

Each app has a plain vector icon, drawn with shapes only, 1024 by 1024 with the
macOS margin: [`icons/pledge.svg`](icons/pledge.svg) (a key on blue) and
[`icons/preserve.svg`](icons/preserve.svg) (a stack of storage on green). To
change an icon, **replace that one file** with another SVG of the same size and
keep its name; nothing else changes. Keep it to plain shapes (no text, no filter,
no embedded image): the build reads it with the system's own SVG support, and
art that is not plain may draw wrong or not at all.

The build makes the `.icns` on the Mac: `bundle.sh` calls [`icon.sh`](icon.sh),
which has [`icons/render.swift`](icons/render.swift) (`swift`, AppKit) draw the
ten sizes of an iconset and packs them with `iconutil`. It stops, and removes the
half-made bundle, where either tool is missing or draws nothing. The
guest has neither tool: there only the source, the plist's key, the script's steps
and the package's file lists are checked, not that an icon is drawn. That the SVG
reads and the sizes come out right is shown by the first release run on a Mac,
where Finder and Launchpad show the two icons instead of the generic one.

Not an app: the key holder `pledge-key-holder.app` has none. Nobody opens it (a
launch agent starts it from `/usr/local/libexec/pledge`, a place Finder does not
show), and it is built, signed with its entitlements and profile, by
`crates/p-ledge/mac` and not here. Where System Settings lists it under Login
Items it may show a generic icon; that was not looked at.

## The hand check

For pledge's app, `crates/p-ledge/mac/hand-test/app-run.sh`, from the root of the checkout on a
Mac, builds, runs `front-checks`, shows the app against a `pledge` of the
checkout and asks the person only what needs eyes. At a release candidate it is a
part of the one session (`ci/hand-test/session.sh`, whose `--list` names its two
properties and minutes). The VPN row needs a site with a VPN, which a pledge of the checkout has
none: the property `pledgeappvpn` is shown by `crates/p-ledge/mac/hand-test/vpn-run.sh --app`, with
the installed app against a pledge of the run, in the place of the command line for taking the
certificate and retiring the key (`crates/p-ledge/doc/vpn-on-a-mac.md`, steps 37 to 39). What the
guest checks of it is `the_vpn_row_is_worded_from_codes_only` in `front-checks`. That a release's `pledge` lets the installed app in, and
not its program signed ad hoc, is a part of the package's hand check instead
(`crates/p-ledge/mac/hand-test/package-run.sh --phase app`, a third property).

preserve's app has no run against a preserve of the checkout, since a Mac's
preserve takes no local target. That a release's `pledge` lets the installed app
in, and not its program signed ad hoc, is `package-run.sh --phase preserve-app`.
What a person sees and does with it is looked at with `--rc 2` only, against the
person's own preserve and pledge, in
`crates/p-reserve/mac/hand-test/first-backup-run.sh`: its properties `appsetup`,
`app`, `appaccess`, `appcounts`, `appsettings` (the folders and the list of what is left out changed in the
app, with a part that `p-reserve.toml` declares shown and not changeable), `notify` and `loginitem` (the
notifications and the login item of both apps).

## pledge's app

`swift run pledge-app [--socket-dir D]` on a Mac, macOS 13 or later. It finds
`control.sock` where `pledge` the command line finds it.

- It shows the keys, the VPN, the programs that are admitted or blocked, the
  delegations and the record, and keeps them current by `events.subscribe`
  (the event `vpn` carries the whole of `status.vpn`, the renewal's state
  included). Where pledge is not connected it shows nothing, not what it showed
  before.
- It can make a shared key, retire a key, admit, block or forget a program and
  withdraw a delegation. What widens something waits for pledge's own question.
  Setting pledge up, the other keys and starting an agent stay with the command
  line.
- **The VPN** is one row "VPN" in the keys pane, and no row where pledge was set
  up with no VPN. It is worded from codes only (`status.vpn`, `keys.list`'s
  `vpn`, the renewal's `cause`); pledge's own sentences (`why`, `problem`,
  `told`) and the path of the profile it wrote are never shown. The row says
  where the key stands (no certificate yet, a certificate until a date, a
  profile written or a renewed one that waits, how the renewal stands) and has
  the one button that goes with it: "Take certificate file..." (an open panel
  for one file of at most 16 KiB, sent as base64 to `vpn.certificate`), "Open
  profile" (`vpn.profile`), or, where the key cannot be used, "Retire VPN
  key..." (`vpn.retire`, after an alert in the app; pledge asks the person's
  presence). "Retire VPN key..." is in the row's menu in every state with a key.
  After a certificate that has ended there is no button but that one. A call
  that waits for macOS's question about trusting the site's root (up to five
  minutes) is shown as running and holds no window. The profile is installed in
  System Settings by the person: macOS installs no profile silently, and the
  app says so, and that the profile `<site> VPN` is removed there after a
  retirement. Which commands the app may call is pledge's rule per command and
  peer and does not change: preserve's app has no `vpn.*`.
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

## preserve's app

`swift run preserve-app [--socket-dir D] [--pledge-socket-dir D]` on a Mac, macOS
13 or later. `--socket-dir` is the directory of preserve's `p-reserve.sock`, by
default `~/Library/Application Support/p-reserve`; the other is pledge's, found as
pledge's app finds it. Everything it shows comes from preserve's socket
([`socket-protocol.md`](../../crates/p-reserve/doc/socket-protocol.md)); what the
daemon does not list in `can` is not offered. It says "preserve is not running"
and shows nothing old where it is not connected.

- **Menu bar**: the overall level, "Back up now" for every declared pair, one
  after the other.
- **Backup**: each pair with its level, age, last run, the files and size of its last snapshot
  and reasons (for `empty-snapshot` "The last backup holds no files. Check what is left out.", for `snapshot-shrank`
  the two counts), its schedule, its running job; "Back up now" and "Cancel". Full Disk Access that is missing is
  a notice with a button to its pane of System Settings. Above the pairs, **When**: where the schedule comes from (the
  Mac's standard, the person's choice, or `p-reserve.toml`) and, where it is not the file's, three picks (the time
  between backups, the longest wait for a quiet moment, the quiet moment) and "Only on external power", each offering
  only what preserve's `settings.bounds` allow, with "Save", "Read again" and "Use the standard schedule"; the network
  and the repository's answer hold a run as the site has it and are said, not offered. Where the site's limit has
  fallen below what the person set, the pane says that preserve goes by the limit.
- **What is backed up**: the folders that are backed up and where they come from (the default home folder, the
  person's own choice, or `p-reserve.toml`), "Add a folder..." (inside the home folder), "Remove" (never the last one) and
  "Back up my home folder"; below them the list of what is left out of every folder, as an editor over
  `~/.backup_excludes` (the standard list shown as lines until it is saved), "Save", "Read again" and "Use the standard
  list...". Each change names the `revision` of what the app showed; the app checks nothing itself and shows preserve's
  refusal in words, a refused line by its number. A part `p-reserve.toml` declares is shown and not offered for change.
  "What is backed up" is also what a backup of nothing (`empty-snapshot`) leads to, by a button on the pair. A folder
  added inside another that is backed up (the home folder, while the folders are the default) is in both: the pane
  says "<folder> lies inside <folder>, which is backed up too, so its files are in both." and offers "Stop backing up"
  the outer one (the model rule is `PreserveSettings.nested()`, the words `Words.nestedSource`; no request is new).
- **Snapshots**: the snapshots of a target, with the files and size of each where it has them, their folders, a preview of the first
  64 KiB of a file as text, and the restore of one entry to a new place. It
  remembers, while it runs, where its own restores write: the job names no path.
- **Jobs**: the running jobs and the last ones, with "Cancel".
- **Repository**: how each target's last prune, check and restore test ended, and
  asking for one. Above them, **How long snapshots are kept**: where the retention comes from (the site's, which
  binds, `p-reserve.toml`, the person's choice or the standard) and its rules in words; where the person may change it,
  one field per rule (a number, or `all`, empty for a rule not used), "Save", "Read again" and "Use the standard
  retention". Before rules that keep fewer snapshots than the present ones are saved the app has preserve count them
  (`retention.preview`: how many a prune by them would keep and forget, against the present rules) and asks once;
  where the snapshots cannot be counted it asks all the same, saying so.
- **Setup**: asks pledge for the site's target and whether it holds preserve's
  key, has preserve take the target, shows the repository password once, then file
  access, what is backed up and the first backup. It makes no key and shows none.
  The password is kept nowhere; "Copy" puts it on the pasteboard for this Mac only,
  marked as concealed, and it is taken off when the step is left. Closing the
  window keeps the password until the person says it is stored; leaving the pane or
  quitting asks once more.

Where macOS asks the person (reading or restoring, check, restore test), the app
shows the question in every pane and offers only to decline it. It changes what is
backed up, the schedule and the retention only through the panes above, by preserve's requests, within what the site
allows.

**Notifications and the login item** (both apps, the record `what-the-mac-apps-gain-for-the-next-candidate`, point 4
and point 6, question 1). Each app posts through the system's user notifications of its own bundle, while it runs;
neither daemon posts, since a notification needs a bundle. At its first start the app asks macOS once for alerts and
sound (no badge), and registers itself as a login item (`SMAppService.mainApp`, shown in System Settings under Login
Items); the menu of the menu bar item has "Start at login" to switch it off, and it is not registered again after that.
No entitlement is used, and no interruption level but the ordinary one. Where the person refused notifications, the
window says so with a button for the system's settings, shows the same states as always and never asks again by itself.

The rule is in the models (`PreserveAlerts`, `PledgeAlerts`, with the book `AlertBook` in `SocketClient`), as values,
so that `front-checks` holds it with no Mac. A state notifies on the change into it, once; again at most once a day
while it lasts; once at the app's start where it is there then; and it is withdrawn when it ends. A call posts one
notification at most (the next follows with the next call, which the app makes at each change and each minute). The
words are fixed per kind, with a number of days and a date only: no path, no name of a source, a target, a site, a
person or an account, no `why`, `problem` or `told`.

| App | Notification (title, body) |
|---|---|
| preserve | a pair is stale or was never seen past its grace: "No backup for N days", "Your Mac's backup has not completed since DATE." (or "No backup yet") |
| preserve | a pair is overdue and its last run failed: "Backups are failing", "The last backups did not complete. Open preserve to see why." |
| preserve | `no-file-access` or `excludes-refused` is the cause: "Backup needs your attention", "preserve cannot read your files." / "Your list of what is left out cannot be used." |
| preserve | `empty-snapshot`: "The last backup holds no files", "Check what is left out." |
| preserve | a pair's first success, seen between two states of one connection (an event, no state): "First backup done", "Your Mac is backed up." |
| pledge | `status.vpn.profile.waits`: "A renewed VPN profile waits", "Install it in System Settings before DATE." (DATE is `profile.old_ends`) |
| pledge | `renewal.state` is `refused`, `unusable` or `expired`, or `retrying` with the certificate ending within 7 days: "VPN certificate", "It ends on DATE and is not renewed. Ask an administrator." / "It has ended." |

Never a notification: an approval, a delegation, a login or a setup question (pledge has its own window and the key
holder's prompt for them); a job's progress or success but the first backup; a question of preserve's (macOS draws it);
`snapshot-shrank` (the app shows it). The checks are `a_notification_follows_only_the_listed_changes` and
`a_notification_holds_no_path_or_name` in `front-checks`. That `UNUserNotificationCenter` posts from the bundle with no
entitlement, what the system's question looks like, and what the lock screen shows are the hand properties `notify` and
`loginitem` (`crates/p-reserve/mac/hand-test/first-backup-run.sh`, about 10 and 5 minutes).
Names and paths from preserve are shown and sent back as preserve wrote them;
pledge's strings and a file's own bytes are shown in the escaped form of
`p-ermit`'s rule, a preview's line breaks kept.

**Not shown on a Mac.** The SwiftUI targets have never been compiled, and nothing
of this has run on a Mac: not the apps, not their bundles, signatures or places in
the package, not the hand checks.

preserve's window has one more hand script while its blank window on a Mac is not
confirmed fixed: `crates/p-ledge/mac/hand-test/preserve-look-run.sh`, from the root of
the checkout. It builds preserve's app from the checkout once as the look build and opens
it twice: as it starts (the window preserve, and a second window preserve frozen copy,
the same PaneWindow drawn from a copy of the first connected state that nothing writes
into), and against a directory in which no preserve answers. It asks one question per
window: whether the side bar with the six panes is there. It takes y, yes, n and no in
any case and asks again for anything else. After each window run it reads the last text
dump itself and says per window whether the split view is as high as the content of its
window; the RESULT line carries that as `layout-fixed=preserve=ok,...` beside the
answers, and a window that is `higher` or `lower` is named in the record with the sizes of
its content view, its split view and the split view's platform host.

The window of both apps (`PaneWindow` in `AppFrame`) is as high as it is given, whatever a
pane or a notice asks for: the detail column is a `GeometryReader`, so that no content sets
the height of the window, and a notice that is higher than a third of the column scrolls
there. A pane higher than the column scrolls in its own scroll view, as before. The window
opens at 900 by 440 points and is at least 760 by 440.

The look build is `swift build` with `-Xswiftc -DPRESERVE_LOOK`, which only that script
gives. `Sources/PreserveApp/Look.swift` is compiled only then, and the three small hooks
in `PreserveApp.swift` sit in `#if PRESERVE_LOOK`; `package.sh` gives no flag, so the
release build holds none of it (a binary of it has no string `PRESERVE_LOOK_DIR`). The
look build writes only where the environment variable `PRESERVE_LOOK_DIR` names a
directory, which the script sets. It reads and changes nothing in the window or the
model. At three moments (the window is up; right after the first state that is not
"connecting"; two seconds later) it writes a text file with what the model hands the side
bar and, for each window titled preserve, its view tree (class, address, frame, hidden,
alpha, number of subviews, a split view's arranged subviews and whether each is
collapsed, the side bar table's rows and row views), and a PNG of each window's content
drawn by the view itself (no screen recording permission).

What a view says on its way in or out (`onAppear`, `onDisappear`, the list's selection
setter) writes into no model that the window draws from, or writes only what is not
already so: the window is being laid out then, and a write that publishes there lands
inside that layout.
