# The package of a release on a Mac: install, the launch agents, the built-in key holder, take away

*Runbook.*

A hand check for the owner, on their own Mac, in a Terminal window of the
logged-in session (not over `ssh`, where the GUI session's services are not
reached), with the network up. It is the first time the signed and notarized
package that `ci/package/sign-mac.sh` makes is installed, and the first time a
`pledge` that has its key holder and its dialog program built in
([`../SPEC.md`](../SPEC.md), section 8, "The package's form") starts against
the services the package loads, among them `pledge serve` itself as a launch agent
of the person's session, with no terminal ([`../SPEC.md`](../SPEC.md), section 7). It
is **built, not run**: nothing of this page has run on a Mac.

It is the package's part of the operator's hand test
([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md),
"The pieces to build, in order", 9), and comes after the first signed run and
the first approval on a Mac ([`holder-for-a-mac.md`](holder-for-a-mac.md),
[`first-approval-on-a-mac.md`](first-approval-on-a-mac.md)), which show the
holder, the dialog and an approval with the hand-signed builds and the
identifiers of the hand checks. **This page makes no key and removes none.** The
package's holder has the release's identifier, so a key made through it lies in
the person's own group, and the approval with the package's holder is a step of
its own that this page does not take: it is what the person does after the
installation. What it leaves is an uninstalled Mac.

One script runs the page and writes the record,
[`../mac/hand-test/package-run.sh`](../mac/hand-test/package-run.sh); this page
says what each step runs and shows. Run it from `crates/p-ledge/mac`, on the
checkout of the release's commit:

```
sh hand-test/package-run.sh
sh hand-test/package-run.sh --undo
sh hand-test/package-run.sh --check-pages
```

**It takes no value.** The release is the tag `release-*` on the checkout's
commit, the package the one `sign-mac.sh` made of it under
`$HOME/procession-archives/`, the team that of the keychain's `Developer ID
Application` identity. The key holder's profile is the one the build scripts'
values name (`holder_profile=` in
`$HOME/procession-archives/mac-release.values`), else the one
[`mvp-install.md`](../../../doc/mvp-install.md), section 2, keeps under
`$HOME/procession-archives/profiles/`, else the downloaded one for that team's
holder (macOS may ask whether Terminal may access the Downloads folder). Where
there are several of one, one question asks for its number; where no profile is
found, it asks for its path. It stops where tracked files of the checkout are
changed.

**In five parts,** so that other checks run while the package is installed
([`setup-on-a-mac.md`](setup-on-a-mac.md), and steps 24, 28, 29 and 30a of
[`first-approval-on-a-mac.md`](first-approval-on-a-mac.md)):

```
sh hand-test/package-run.sh --phase install
sh hand-test/package-run.sh --phase checks
sh hand-test/package-run.sh --phase app
sh hand-test/package-run.sh --phase preserve-app
sh hand-test/package-run.sh --phase remove
```

`install` is steps 1 to 5 and asks for the password of `sudo`. `checks` is steps
6 to 30, 39, 40, 44, 45 (after 12), 38 (which stands after 14) and 37, asks nothing and leaves the package installed with its services
loaded. `app` is steps 41 to 43 and 37: that the release's `pledge` lets in the
installed `pledge.app` and drops a copy of its program that is signed ad hoc: one
button in the app and the system's prompt. `preserve-app` is steps 46, 47, 48 and 37,
the same of `preserve.app`, whose commands only read: the person says what its
Setup pane shows, and then that its window is drawn. These two need the person for more than a password, about 2
minutes and about 3 minutes (estimates, not measured), and each refuses to start while its
installed app runs. `remove` is steps 31 to 36. What
`install` found the four others take
from `$HOME/procession-archives/hand-checks/package.state`. A part that stops
takes the package away, as a whole run does.

The record goes to `~/procession-archives/hand-checks/`, one for each part; the
last line the script prints is its path, to send back. The steps ask for the
password of `sudo` (the installation, its log and the removal), and name each
use.

It is valid for the commit the package was made for: the record has the date,
`sw_vers` and what each step showed. Where a step shows something else than it
says, the script writes down the whole line and goes on, unless the step says
stop. A step marked **to see** has no known answer.

## The values and the state directory

By hand, from the root of the checkout; look at each value before it is used,
since where there are several the first is taken:

```sh
TAG=$(git tag --points-at HEAD --list 'release-*' | head -n 1)
PKG=$HOME/procession-archives/$TAG/mac/release/procession-$TAG-arm64.pkg
TEAM=$(security find-identity -v -p codesigning | sed -n 's/.*"Developer ID Application: .*(\([A-Z0-9]\{10\}\))"$/\1/p' | head -n 1)
COMMIT12=$(git rev-parse --short=12 HEAD)
HOLDER_ID=de.c-it-work.procession.pledge.holder
HOLDER_PROFILE=$(sed -n 's/^holder_profile=//p' $HOME/procession-archives/mac-release.values 2> /dev/null | head -n 1)
[ -f "$HOLDER_PROFILE" ] || HOLDER_PROFILE=$HOME/procession-archives/profiles/pledge-holder-release.provisionprofile
[ -f "$HOLDER_PROFILE" ] || HOLDER_PROFILE=$(grep -la "$TEAM.$HOLDER_ID" $HOME/Downloads/*.provisionprofile | head -n 1)
SERVE_ID=de.c-it-work.procession.pledge.serve
PRESERVE_SERVE_ID=de.c-it-work.procession.preserve.serve
LIB=/usr/local/libexec/pledge
APP=/Applications/pledge.app
PAPP=/Applications/preserve.app
R=$(mktemp -d /tmp/pledge-package.XXXXXX)
mkdir -p $R/state $R/run
chmod 700 $R $R/state $R/run
```

`COMMIT12` is the first twelve characters of the release's commit. `$R` is the state
directory and the socket directory of this run, for the `pledge serve` that
steps 22 to 29 start. **The launch agent's `pledge serve` (steps 15 to 20 and 30 to 35)
is the package's own and has no options: it uses the person's own state directory
and `$TMPDIR/pledge`, as every `pledge` started without options does.** On a Mac
whose person has used `pledge` there, it opens that state as it is (the record
gets a line, nothing is made or removed); the steps look at its sockets and its
process and run no command of `pledge` against it. End a `pledge serve` started in a
Terminal before the run: it holds the same sockets, and the launch agent then cannot
run.

## The steps

| | Command | What to see |
|---|---|---|
| 1 | `pkgutil --check-signature $PKG` | `Status: signed by a developer certificate issued by Apple for distribution`, `Developer ID Installer:` and `Signed with a trusted timestamp on:`. **To see**: the line about the notarization, as the Mac words it. **Stop** if the status is another |
| 2 | `spctl --assess --type install --verbose $PKG` | `accepted` and `source=Notarized Developer ID`. **Stop** if it says rejected |
| 3 | `ls -d $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /usr/local/bin/pledge $APP $PAPP` | five times `No such file or directory`: nothing of an earlier installation. **Stop** if one is there: the person's own pledge may be using it; take that package away first (step 31's command) or use another Mac |
| 4 | `sudo installer -pkg $PKG -target /` | the password prompt of `sudo`; then `installer: The install was successful.`. **Stop** otherwise: the next steps look at what it put there. Before and after it, `ls -ld /Applications`: the same mode, owner and group, since that directory is the system's . Where another account is logged in with the package's agents or programs: `installer: The install failed`, and nothing is put in place; see the bullet "The refusal where another account is logged in" below. **Stop**: log that account out first |
| 5 | `sudo grep 'pledge package:' /var/log/install.log` | the scripts' lines of this installation (older ones of earlier installations may stand above), among them `pledge package: loaded de.c-it-work.procession.pledge.holder.asking for the user` `pledge package: loaded de.c-it-work.procession.pledge.holder.automatic for the user` `pledge package: loaded de.c-it-work.procession.pledge.serve for the user` and `pledge package: loaded de.c-it-work.procession.preserve.serve for the user`. **To see**: whether the installer logs a script's output at all; where the lines are not there, steps 13 and 14 show whether the services are loaded |
| 6 | `ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-key-holder.app $LIB/pledge-dialog $LIB/uninstall.sh /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist /Library/LaunchAgents/$SERVE_ID.plist /Library/LaunchAgents/$PRESERVE_SERVE_ID.plist /usr/local/bin/pledge` | eleven lines, each owned by `root` and with no `w` for group or others. **Stop** if the account owns `/usr/local` or `/usr/local/libexec`: `pledge serve` refuses the dialog there; say which |
| 7 | `codesign --verify --strict --verbose=2 /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB/pledge-dialog $LIB/pledge-key-holder.app` | five times `valid on disk` and five times `satisfies its Designated Requirement` |
| 8 | `codesign --display --verbose=4 $LIB/pledge-key-holder.app` | `Identifier=` with the holder identifier, `TeamIdentifier=` with the team, `flags=0x10000(runtime)`, `Authority=Developer ID Application:` and a `Timestamp=` |
| 9 | `codesign --display --verbose=4 $LIB/pledge-dialog` | `Identifier=de.c-it-work.procession.dialog`, the team, `flags=0x10000(runtime)` and a `Timestamp=` |
| 10 | `codesign --display --verbose=4 /usr/local/bin/pledge` | `Identifier=de.c-it-work.procession.pledge`, the team, `flags=0x10000(runtime)` and a `Timestamp=` |
| 11 | `codesign --display --entitlements - $LIB/pledge-key-holder.app` | exactly three entitlements: `com.apple.application-identifier` and `keychain-access-groups`, with the team, a dot and the holder identifier, and `com.apple.developer.team-identifier` with the team; no `get-task-allow` |
| 12 | `cmp $HOLDER_PROFILE $LIB/pledge-key-holder.app/Contents/embedded.provisionprofile` | nothing, exit 0: the bundle carries the profile that was given |
| 39 | `ls -ld $APP $APP/Contents/Info.plist $APP/Contents/MacOS/pledge-app $APP/Contents/Resources/pledge.icns; codesign --verify --strict --verbose=2 $APP; codesign --display --verbose=4 $APP` | pledge's app is where the package puts it, with its list, its program and its icon, `root`'s alone; `valid on disk`, `satisfies its Designated Requirement`, `Identifier=de.c-it-work.procession.pledge.app`, the team's `TeamIdentifier`, `flags=0x10000(runtime)`, `Authority=Developer ID Application:`, `Timestamp=` |
| 40 | `codesign --display --entitlements - $APP` | no entitlement: nothing that names one, neither `[Key]` nor `<key>` |
| 44 | `ls -ld $PAPP $PAPP/Contents/Info.plist $PAPP/Contents/MacOS/preserve-app $PAPP/Contents/Resources/preserve.icns; codesign --verify --strict --verbose=2 $PAPP; codesign --display --verbose=4 $PAPP` | preserve's app, as step 39 shows pledge's (list, program and icon): `root`'s alone, valid, `Identifier=de.c-it-work.procession.preserve.app`, the team, the hardened runtime and a timestamp |
| 45 | `codesign --display --entitlements - $PAPP` | no entitlement, as in step 40 |
| 13 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `state = not running` and `program = ` with the path of the program inside the bundle in `/usr/local/libexec/pledge`. **To see**: whether the service is loaded here at all: the installer loads it only for the person logged in at the console. If `Could not find service`: the next login loads it; log out and in again, then go on with step 13 |
| 14 | `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | as step 13 |
| 38 | `launchctl print gui/$(id -u)/$PRESERVE_SERVE_ID; ls "$HOME/Library/Application Support/p-reserve"` | `preserve serve` runs as its launch agent, with or without a configuration of the person's: `state = running`, `program = /usr/local/bin/preserve`, under `arguments` the one argument `serve`, and its socket `p-reserve.sock` in the state directory. Where it does not run, the person's `p-reserve.toml` there may be one that is refused |
| 15 | `launchctl print gui/$(id -u)/$SERVE_ID` | the script looks for up to 40 seconds first: `launchd` starts `pledge serve` at the installation, as the person logged in, with no terminal. Then `state = running`, `program = /usr/local/bin/pledge` and, under `arguments`, the one argument `serve`. **Stop** if it does not run: a `pledge serve` of a Terminal holds the same sockets (end it, then run this again), or the person's `config.json` is refused by the package's pledge; the script then runs `pledge serve` for five seconds with the same defaults and writes what it said, since the job's own words go nowhere. `Could not find service`: nobody was logged in at the console at the installation; log out and in, then run this again |
| 16 | `lsof -nP -a -p $JOB_PID -U` | the sockets that process holds: `/pledge/agent.sock`, `/pledge/control.sock` and `/pledge/service.sock`. **To see**: that they lie in a directory `pledge` under this Terminal's `$TMPDIR`, where a `pledge` started here looks without options (the script says so where they do not) |
| 17 | `pgrep -fl pledge-key-holder` | two lines, from `launchd`'s start at `pledge serve`'s first messages: one ending `pledge-key-holder asking` and one ending `pledge-key-holder automatic` |
| 18 | `launchctl kill SIGTERM gui/$(id -u)/$SERVE_ID` | no output: the serving pledge ends as if it had failed |
| 19 | `launchctl print gui/$(id -u)/$SERVE_ID` | the script waits up to 60 seconds first. `state = running` again, under another process id than in step 15: the property list has `launchd` start it again after it ended not by its own exit. **To see**: the lines about its end, `last exit code` or `last terminating signal` |
| 20 | `launchctl bootout gui/$(id -u)/$SERVE_ID; sleep 2; pgrep -fl 'pledge serve'` | no output at all: the job is ended, and no `pledge serve` is left. From here the key holder's two services serve steps 22 to 29 alone |
| 21 | `/usr/local/bin/pledge --version` | `pledge ` and the version, then the release and the commit: `(release` the tag, `built from` the commit's twelve characters |
| 22 | `/usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | the script runs it in the background. No `config.json` is there. Expect `pledge: use these directories with every command:`, then `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, then `pledge: serving. SSH agent socket:` with a path under `$R/run`. No prompt, no dialog. **Stop** if `pledge serve` ends or never says that it serves; its words say why: `key_holder_service needs a pledge signed by a team`, `the key holder service is not there`, `the key holder does not satisfy its requirement` or `the dialog program built into this pledge:` |
| 23 | `pgrep -fl pledge-key-holder` | two lines, from `launchd`'s start at pledge's first messages: one ending `pledge-key-holder asking` and one ending `pledge-key-holder automatic` |
| 24 | `/usr/local/bin/pledge status --state-dir $R/state --socket-dir $R/run` | a line `keys:`, with nothing under it that a key made. No dialog |
| 25 | `kill $SERVE_PID; sleep 2; pgrep -fl pledge-key-holder` | the script ends the serving pledge. Then no line: a holder ends when the last connection to it ends. **To see**: any line left |
| 26 | `printf '{"key_holder":"/usr/bin/true"}\n' > $R/state/config.json; chmod 600 $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once, and the words `key_holder in config.json: it names a key holder program` and `config.json cannot turn them off or name others`; never `pledge: serving.` |
| 27 | `printf '{"key_holder_service":"org.example.other.holder"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once: `key_holder_service in config.json: it names another key holder than the one built in`; never `pledge: serving.` |
| 28 | `printf '{"dialog":"/usr/bin/true"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once: `dialog in config.json: it names another dialog program than the one built in`; never `pledge: serving.` |
| 29 | `rm $R/state/config.json; launchctl bootout gui/$(id -u)/$HOLDER_ID.asking; launchctl bootout gui/$(id -u)/$HOLDER_ID.automatic; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | nothing from the two `bootout`s; then pledge ends and says `the key holder service is not there: it comes with the package`; never `pledge: serving.` and never the warning of the development form: it does not fall back to keys in files. **To see**: the whole line |
| 30 | `launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.asking.plist; launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.automatic.plist; launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$SERVE_ID.plist` | no output: the three services are loaded again, and `pledge serve` starts at its load (the script looks for it for 40 seconds; **to see** if it does not run, since the next step ends it either way) |
| 41 | `/usr/local/bin/pledge programs block /usr/bin/example-one --state-dir $R/state --socket-dir $R/run; /usr/local/bin/pledge programs list --state-dir $R/state --socket-dir $R/run` | the script starts step 22's `pledge serve` again, in the background. It says `pledge: control socket: only programs signed by team` the team `may use it`: the release's rule. Then the line `blocked  /usr/bin/example-one`: a rule for the app to show. Neither asks anything |
| 42 | `open -n $APP --args --socket-dir $R/run` | after a return of yours, the installed `pledge.app` opens as it does for a person, pointed at this run's `pledge`. **You**: choose Programs, press Forget on `/usr/bin/example-one`, confirm the system's prompt, which names that (`pledge` asks, since a lifted block widens). The script reads `/usr/local/bin/pledge history --state-dir $R/state --socket-dir $R/run` until it holds `event program-forgotten program=/usr/bin/example-one`: only the app sent that command, so `pledge` let it in. `pledge serve` has no line `control socket: a connection was dropped`. The script ends the app. What the app shows is not looked at here |
| 43 | `mkdir $R/copy && cp $APP/Contents/MacOS/pledge-app $R/copy/pledge-app && codesign --force --sign - --identifier de.c-it-work.procession.pledge.app $R/copy/pledge-app && codesign --display --verbose=4 $R/copy/pledge-app` | the app's own program, copied and signed ad hoc under its own identifier: `Signature=adhoc`, `Identifier=de.c-it-work.procession.pledge.app`. The script runs `$R/copy/pledge-app --socket-dir $R/run`, and `pledge serve` says `control socket: a connection was dropped: it is not code that holds a Developer ID signature` (and more). Nobody is needed; a window of the copy may open. The script ends the copy, runs `rm -r $R/copy` and ends `pledge serve` |
| 46 | `open -n $PAPP --args --pledge-socket-dir $R/run --socket-dir $R/none` | the script starts step 22's `pledge serve` again and looks for the release's rule as in step 41. After a return of yours the installed `preserve.app` opens, pointed at this run's `pledge` and at no `preserve`. **You**: choose Setup, and say whether it shows at its first step `pledge answers.` and at its second `The site states no backup for you.`: this `pledge` was set up from no bundle, so that is the answer to `backup.target`, which a program that is not let in never gets. No line of `pledge` says it dropped a connection. The script ends the app |
| 47 | `mkdir $R/copy && cp $PAPP/Contents/MacOS/preserve-app $R/copy/preserve-app && codesign --force --sign - --identifier de.c-it-work.procession.preserve.app $R/copy/preserve-app && codesign --display --verbose=4 $R/copy/preserve-app` | as step 43, of preserve's app: `Signature=adhoc`, `Identifier=de.c-it-work.procession.preserve.app`. The script runs `$R/copy/preserve-app --pledge-socket-dir $R/run --socket-dir $R/none`. **You**: choose Setup in the copy's window, since the app asks `pledge` only there. `pledge` says `control socket: a connection was dropped: it is not code that holds a Developer ID signature`. Then the script ends the copy and removes it (`rm -r $R/copy`), and ends the serving `pledge` |
| 48 | `open -n $PAPP` | the installed `preserve.app` opens as it does for a person: no argument, so against the launch agent's `preserve serve` of step 38 and the person's own `pledge`, on a Mac that has no site bundle and no backup target (the script looks for the socket of step 38 first). **You**: say whether the window shows a side bar with `Backup, Snapshots, Jobs, Repository and Setup`, and on its right a notice or a pane, and not an empty window (no window: the drive symbol in the menu bar, Open window). Where it does not, the script takes a sample of the app and its log of the last two minutes into `~/procession-archives/hand-checks`, and says where. The script ends the app. What the window shows with a site is [`first-backup-run.sh`](../../p-reserve/mac/hand-test/first-backup-run.sh)'s |
| 31 | `sudo sh $LIB/uninstall.sh` | the password prompt of `sudo` (it may not ask again); then `pledge package: removed.`. Where another account is logged in with the package's agents or programs: the lines `STOP: another account is logged in ...` naming it, exit code 1, nothing removed. **Stop**: log that account out first |
| 32 | `ls -d /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist /Library/LaunchAgents/$SERVE_ID.plist /Library/LaunchAgents/$PRESERVE_SERVE_ID.plist $APP $PAPP` | ten times `No such file or directory` |
| 33 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `Could not find service` |
| 34 | `launchctl print gui/$(id -u)/$SERVE_ID; launchctl print gui/$(id -u)/$PRESERVE_SERVE_ID` | twice `Could not find service`: the removal ended the jobs of `pledge serve` and of `preserve serve` too |
| 35 | `pgrep -fl 'pledge serve'` | no output: no `pledge serve` is running |
| 36 | `pkgutil --pkg-info de.c-it-work.procession.pkg` | `No receipt for 'de.c-it-work.procession.pkg' found at '/'.`: the system forgot the package |
| 37 | `rm -r $R` | no output |

## What it leaves

An uninstalled Mac, and a record; after `--phase install`, `--phase checks`, `--phase app` and `--phase preserve-app`
the package stays until `--phase remove` or `--undo`. The keychain has nothing of this run. The
launch agent's `pledge serve` opened the person's own state directory (steps 15
to 20 and the start in step 30) and left it as it found it, with the lines its
start put in the record, and `uninstall.sh` removes no state. A run
that stops after step 4 uninstalls the package itself (step 31's command), ends
its `pledge serve`, the apps and the copies of steps 43 and 47 and removes `$R`, in which
a copy lies, so that no end of the script leaves it (a power loss or `kill -9`
does, until `--undo`); `--undo` does the same for a run that
could not, and says what is still there. Only a package that this script
installed is taken away: one that was there before stays, and the script says
how to remove it. The launch agent's `preserve serve` makes
`~/Library/Application Support/p-reserve` where it is not there, with a ledger
that names no run, and that stays: `uninstall.sh` removes no state.

## What this page does not show

- **pledge's app in use**: steps 41 to 43 show only that the release's `pledge`
  lets the installed app's command in and drops the same program signed ad hoc.
  What a person sees of the app is in
  [`../mac/hand-test/app-run.sh`](../mac/hand-test/app-run.sh), against a `pledge`
  of the checkout. Not shown: the app opened without `--socket-dir` against the
  launch agent's `pledge serve` (this run changes nothing in the person's own
  state), and a copy signed with a Developer ID of another team or without the
  hardened runtime (the rule for those is tested against a model,
  `src/control_rules.rs`).
- **preserve's app in use**: steps 46 and 47 show only that the release's `pledge`
  answers the installed app's `status` and `backup.target` and drops the same
  program signed ad hoc; step 48 only that its window is drawn on a Mac with no
  site, against the launch agent's `preserve serve`. `keys.list` is not asked by this `pledge`'s answers, and
  that every other command is refused to a program under the app's identifier is
  [`../mac/hand-test/control-run.sh`](../mac/hand-test/control-run.sh)'s. What a
  person sees of the app with a backup is in
  [`../../p-reserve/mac/hand-test/first-backup-run.sh`](../../p-reserve/mac/hand-test/first-backup-run.sh).
- **A backup by the installed `preserve`**: step 38 shows only that its
  daemon runs. Its first backup and restore have a hand check of their own,
  [`first-backup-run.sh`](../../p-reserve/mac/hand-test/first-backup-run.sh).
- **A person's setup with the package's holder**: that is
  [`setup-on-a-mac.md`](setup-on-a-mac.md), after this page.
- **An approval with the package's holder**: the dialog, the prompt and a
  signature in the person's own group. The package is installed, and
  [`first-approval-on-a-mac.md`](first-approval-on-a-mac.md)'s steps from 14
  on show what a holder and a dialog do; for the package's identifiers they are
  the person's first steps with the installed release.
- **What an installed holder does when its profile has expired**
  ([the ADR](../adr/mac-holder-binds-each-request-to-pledge.md), "What it leaves
  open").
- **An installation over an earlier release**: the scripts end the old
  `pledge serve` and the old holder first; no step installs twice.
- **A question in the window of the launch agent's `pledge serve`**: the window
  with pledge's own code is [`dialog-for-a-mac.md`](dialog-for-a-mac.md), and an
  approval with the package is the person's first steps after it. Whether a
  window opens from a `pledge serve` that `launchd` started is not shown here.
- **What the launch agent's `pledge serve` says**: nothing is kept; its
  standard error goes nowhere. Where it does not run, `launchctl print
  gui/$(id -u)/$SERVE_ID` says `last exit code`, and `launchctl bootout
  gui/$(id -u)/$SERVE_ID` followed by `pledge serve` in a Terminal says why;
  step 15's script does the second where the job does not run.
- **Another person's login**: the property list lies in `/Library/LaunchAgents`,
  so `launchd` starts `pledge serve` for every account that logs in at this Mac.
- **The refusal where another account is logged in**: `preinstall` (step 4) and
  `uninstall.sh` (step 31) change nothing and stop with exit code 1 while an account
  other than the one in front has a graphical session (a `loginwindow` process of its
  own) in which one of the four agents of the package is loaded
  (`launchctl print gui/<its user id>/<label>` finds it) or one of its programs runs
  (`/usr/local/bin/pledge`, `pact` or `preserve`, anything under
  `/usr/local/libexec/pledge/`, the two apps). Each such account is named with what
  was found, and the account is to be logged out (Apple menu, Log Out, in that
  account) before the command is run again. The installer words the failure itself;
  the lines of `preinstall` are in `sudo grep 'pledge package:' /var/log/install.log`,
  and `uninstall.sh` prints its lines to the Terminal. Ending another account's agents from
  `root` is not built, since a `bootout` and `bootstrap` into another account's
  domain was never verified. An account without a graphical session has none of the
  agents loaded, and what it runs from a terminal is not asked. **Not run, not
  verified on a Mac**: that `dscl`, `ps -axo uid=,comm=` and `launchctl print
  gui/<id>/<label>` give what the script reads from them as `root`, that `ps` names
  the programs by their full path, and that an installer stops at a `preinstall`
  that exits 1 before it puts anything in place. A test against a model of
  `launchctl` would show none of it; this page's steps 4 and 31 never meet the refusal
  on a Mac where nobody else is logged in.
- **A Mac where the account owns `/usr/local`**: step 6 stops there.
