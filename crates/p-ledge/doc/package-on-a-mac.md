# The package of a release on a Mac: install, the built-in key holder, take away

*Runbook.*

A hand check for the owner, on their own Mac, in a Terminal window of the
logged-in session (not over `ssh`, where the GUI session's services are not
reached), with the network up. It is the first time the signed and notarized
package that `ci/package/sign-mac.sh` makes is installed, and the first time a
`pledge` that has its key holder and its dialog program built in
([`../SPEC.md`](../SPEC.md), section 8, "The package's form") starts against
the services the package loads. It is **built, not run**: nothing of this page
has run on a Mac.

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
commit the package was made for:

```
sh hand-test/package-run.sh --package PKG --holder-profile PATH --team TEAM --tag TAG
sh hand-test/package-run.sh --undo
sh hand-test/package-run.sh --check-pages
```

`PKG` is the path `sign-mac.sh` printed in its step 8, `PATH` the file it and
`build-mac.sh` were given as `--holder-profile`, `TAG` the release, `TEAM` the
team. The record goes to `~/procession-archives/hand-checks/`; the last line
the script prints is its path, to send back. The steps ask for the password of
`sudo` (the installation, its log and the removal), and name each use.

It is valid for the commit the package was made for: the record has the date,
`sw_vers` and what each step showed. Where a step shows something else than it
says, the script writes down the whole line and goes on, unless the step says
stop. A step marked **to see** has no known answer.

## The values and the state directory

```sh
PKG=...
HOLDER_PROFILE=...
TEAM=...
TAG=...
COMMIT12=...
HOLDER_ID=de.c-it-work.procession.pledge.holder
LIB=/usr/local/libexec/pledge
R=$(mktemp -d /tmp/pledge-package.XXXXXX)
mkdir -p $R/state $R/run
chmod 700 $R $R/state $R/run
```

`COMMIT12` is the first twelve characters of the release's commit: the script
takes them from the tag in its checkout. `$R` is the state
directory and the socket directory of this run: the person's own pledge is not
touched.

## The steps

| | Command | What to see |
|---|---|---|
| 1 | `pkgutil --check-signature $PKG` | `Status: signed by a developer certificate issued by Apple for distribution`, `Developer ID Installer:` and `Signed with a trusted timestamp on:`. **To see**: the line about the notarization, as the Mac words it. **Stop** if the status is another |
| 2 | `spctl --assess --type install --verbose $PKG` | `accepted` and `source=Notarized Developer ID`. **Stop** if it says rejected |
| 3 | `ls -d $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /usr/local/bin/pledge` | three times `No such file or directory`: nothing of an earlier installation. **Stop** if one is there: the person's own pledge may be using it; take that package away first (step 25's command) or use another Mac |
| 4 | `sudo installer -pkg $PKG -target /` | the password prompt of `sudo`; then `installer: The install was successful.`. **Stop** otherwise: the next steps look at what it put there |
| 5 | `sudo grep 'pledge package:' /var/log/install.log` | the scripts' lines of this installation (older ones of earlier installations may stand above), among them `pledge package: loaded de.c-it-work.procession.pledge.holder.asking for the user` and `pledge package: loaded de.c-it-work.procession.pledge.holder.automatic for the user`. **To see**: whether the installer logs a script's output at all; where the lines are not there, steps 13 and 14 show whether the services are loaded |
| 6 | `ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-key-holder.app $LIB/pledge-dialog $LIB/uninstall.sh /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist /usr/local/bin/pledge` | nine lines, each owned by `root` and with no `w` for group or others. **Stop** if the account owns `/usr/local` or `/usr/local/libexec`: `pledge serve` refuses the dialog there; say which |
| 7 | `codesign --verify --strict --verbose=2 /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB/pledge-dialog $LIB/pledge-key-holder.app` | five times `valid on disk` and five times `satisfies its Designated Requirement` |
| 8 | `codesign --display --verbose=4 $LIB/pledge-key-holder.app` | `Identifier=` with the holder identifier, `TeamIdentifier=` with the team, `flags=0x10000(runtime)`, `Authority=Developer ID Application:` and a `Timestamp=` |
| 9 | `codesign --display --verbose=4 $LIB/pledge-dialog` | `Identifier=de.c-it-work.procession.dialog`, the team, `flags=0x10000(runtime)` and a `Timestamp=` |
| 10 | `codesign --display --verbose=4 /usr/local/bin/pledge` | `Identifier=de.c-it-work.procession.pledge`, the team, `flags=0x10000(runtime)` and a `Timestamp=` |
| 11 | `codesign --display --entitlements - $LIB/pledge-key-holder.app` | exactly three entitlements: `com.apple.application-identifier` and `keychain-access-groups`, with the team, a dot and the holder identifier, and `com.apple.developer.team-identifier` with the team; no `get-task-allow` |
| 12 | `cmp $HOLDER_PROFILE $LIB/pledge-key-holder.app/Contents/embedded.provisionprofile` | nothing, exit 0: the bundle carries the profile that was given |
| 13 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `state = not running` and `program = ` with the path of the program inside the bundle in `/usr/local/libexec/pledge`. **To see**: whether the service is loaded here at all: the installer loads it only for the person logged in at the console. If `Could not find service`: the next login loads it; log out and in again, then go on with step 13 |
| 14 | `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | as step 13 |
| 15 | `/usr/local/bin/pledge --version` | `pledge ` and the version, then the release and the commit: `(release` the tag, `built from` the commit's twelve characters |
| 16 | `/usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | the script runs it in the background. No `config.json` is there. Expect `pledge: use these directories with every command:`, then `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, then `pledge: serving. SSH agent socket:` with a path under `$R/run`. No prompt, no dialog. **Stop** if `pledge serve` ends or never says that it serves; its words say why: `key_holder_service needs a pledge signed by a team`, `the key holder service is not there`, `the key holder does not satisfy its requirement` or `the dialog program built into this pledge:` |
| 17 | `pgrep -fl pledge-key-holder` | two lines, from `launchd`'s start at pledge's first messages: one ending `pledge-key-holder asking` and one ending `pledge-key-holder automatic` |
| 18 | `/usr/local/bin/pledge status --state-dir $R/state --socket-dir $R/run` | a line `keys:`, with nothing under it that a key made. No dialog |
| 19 | `kill $SERVE_PID; sleep 2; pgrep -fl pledge-key-holder` | the script ends the serving pledge. Then no line: a holder ends when the last connection to it ends. **To see**: any line left |
| 20 | `printf '{"key_holder":"/usr/bin/true"}\n' > $R/state/config.json; chmod 600 $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once, and the words `key_holder in config.json: it names a key holder program` and `config.json cannot turn them off or name others`; never `pledge: serving.` |
| 21 | `printf '{"key_holder_service":"org.example.other.holder"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once: `key_holder_service in config.json: it names another key holder than the one built in`; never `pledge: serving.` |
| 22 | `printf '{"dialog":"/usr/bin/true"}\n' > $R/state/config.json; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | exit at once: `dialog in config.json: it names another dialog program than the one built in`; never `pledge: serving.` |
| 23 | `rm $R/state/config.json; launchctl bootout gui/$(id -u)/$HOLDER_ID.asking; launchctl bootout gui/$(id -u)/$HOLDER_ID.automatic; /usr/local/bin/pledge serve --state-dir $R/state --socket-dir $R/run` | nothing from the two `bootout`s; then pledge ends and says `the key holder service is not there: it comes with the package`; never `pledge: serving.` and never the warning of the development form: it does not fall back to keys in files. **To see**: the whole line |
| 24 | `launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.asking.plist; launchctl bootstrap gui/$(id -u) /Library/LaunchAgents/$HOLDER_ID.automatic.plist` | no output: the two services are loaded again |
| 25 | `sudo sh $LIB/uninstall.sh` | the password prompt of `sudo` (it may not ask again); then `pledge package: removed.` |
| 26 | `ls -d /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve $LIB /Library/LaunchAgents/$HOLDER_ID.asking.plist /Library/LaunchAgents/$HOLDER_ID.automatic.plist` | six times `No such file or directory` |
| 27 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `Could not find service` |
| 28 | `pkgutil --pkg-info de.c-it-work.procession.pkg` | `No receipt for 'de.c-it-work.procession.pkg' found at '/'.`: the system forgot the package |
| 29 | `rm -r $R` | no output |

## What it leaves

An uninstalled Mac, and a record. The keychain has nothing of this run. A run
that stops after step 4 uninstalls the package itself (step 25's command), ends
its `pledge serve` and removes `$R`; `--undo` does the same for a run that
could not, and says what is still there.

## What this page does not show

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
- **An installation over an earlier release**: the scripts end the old holder
  first; no step installs twice.
- **A Mac where the account owns `/usr/local`**: step 6 stops there.
