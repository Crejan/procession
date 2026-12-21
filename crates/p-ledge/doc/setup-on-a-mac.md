# A person's setup on a Mac from a site bundle, with the key holder

*Runbook.*

A hand check for the owner, on a Mac, in a Terminal window of the logged-in
session (not over `ssh`, where the GUI session's services are not reached), with
the signed package of a release installed
([`package-on-a-mac.md`](package-on-a-mac.md): its script's parts `--phase
install` and `--phase checks` before this run, `--phase remove` after it). It is
what a person does on their first Mac of a site, as one run: the site bundle and its one-time code, `pledge setup` against
the key holder the package built into `pledge`, the four approval keys made in
the holder, the VPN key made in pledge's own file, `pledge status` and `pledge
keys list`, and then what retires all of it. It is **built, not run**: nothing of
this page has run on a Mac, and the key holder's own prompts (a touch or the login
password) are the person's.

It runs against any site's broker: the first site is dai. The administrator
makes the bundle and sends the one-time code by another channel
([`../../../doc/a-persons-approval-keys.md`](../../../doc/a-persons-approval-keys.md),
section 1); this run uses a bundle that is meant for it, and **makes the person's
keys for real in the holder**, which the last steps retire. **Nothing is sent to
the site**: the enrolment file this run makes lies in its directory and is
deleted with it, so the site never hears of these keys. The same bundle and code
can be used again for a setup that is kept, as long as the bundle has not
expired and no enrolment was taken for it.

The run does not show what a person's own pledge does where the account already
serves another site: that setup is refused, because one account serves one site
(`../../../doc/a-persons-approval-keys.md`, section 1, "One account, one site").

One script runs the page and writes the record,
[`../mac/hand-test/setup-run.sh`](../mac/hand-test/setup-run.sh); this page says
what each step runs and shows. Save the bundle to the Downloads folder, then, in
Terminal, from anywhere in the checkout that is on the commit of the installed
package's release:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/setup-run.sh
```

The script takes no value. The release is the tag `release-*` on the checkout's
commit, and it stops where tracked files differ from it. The bundle is the file
`*.pledge` in Downloads; whom it is for, the site, the broker and whether it has a
VPN and a backup are what the bundle says. Where there are several of one, one
question asks for its number; where there is no bundle in Downloads, it asks for
the file. **The one-time code is no argument**: the script runs `pledge setup`,
which asks for it at the terminal and does not show it; type it there.

If it stops, or says that something is left:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/setup-run.sh --undo
```

The record goes to `~/procession-archives/hand-checks/`; the last line the script
prints is its path, to send back. It holds the person, the site, the broker, the
anchors' and the keys' fingerprints and the team's identifier, and no secret.

What needs the person: the one-time code, two questions while pledge's window is
up and one press in it, one question after the setup, and a touch or the login
password where the Mac asks (the setup, and each key that is retired).

It is valid for the commit the package was made for: the record has the date,
`sw_vers` and what each step showed. Where a step shows something else than it
says, the script writes down the whole line and goes on, unless the step says
stop. A step marked **to see** has no known answer.

## The values and the state directory

```sh
PLEDGE=/usr/local/bin/pledge
HOLDER_ID=de.c-it-work.procession.pledge.holder
R=$(mktemp -d /tmp/pledge-setup.XXXXXX)
mkdir -p $R/state $R/run
chmod 700 $R $R/state $R/run
```

The script runs this; nobody types it. `$R` is the state directory and the socket
directory of this run: the person's own pledge is not touched, and it never
retires a key that its own `pledge keys list` does not call its own (the holder
lists every key of its group, and the person's own pledge's keys among them are
`not-own` here). In the rows, `$BUNDLE` is a copy of the bundle the script found,
and `$PERSON`, `$SITE` and `$TAG` are what it found. `pledge setup` is run with
`PATH=/usr/bin:/bin:/usr/sbin:/sbin`, so that it does not find `claude` and does
not register `pact` with it: the script refuses to start where one is there.

## The steps

| | Command | What to see |
|---|---|---|
| 1 | `$PLEDGE --version` | `pledge ` and the version, then `(release` the tag, `built from` the commit's twelve characters. **Stop** if it is another release |
| 2 | `codesign --verify --strict --verbose=2 $PLEDGE` | `valid on disk` and `satisfies its Designated Requirement`. **Stop** if not |
| 3 | `codesign --display --verbose=4 $PLEDGE` | `Identifier=de.c-it-work.procession.pledge`, `flags=0x10000(runtime)` and a `TeamIdentifier=`. **To see**: the team, in the record. **Stop** if the identifier is another |
| 4 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `program =` and the path of the program inside the holder bundle in `/usr/local/libexec/pledge`. **Stop** at `Could not find service`: the installer loads the service only for the person logged in at the console; log out and in again |
| 5 | `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | as step 4 |
| 6 | `cp $BUNDLE $R/bundle.pledge; chmod 600 $R/bundle.pledge` | no output: the bundle is copied, so that the enrolment file is written beside the copy and the Downloads folder stays as it is |
| 7 | `$PLEDGE serve --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with no terminal to ask at: what it asks it asks in its window. No `config.json` is there. Expect `pledge: use these directories with every command:`, then `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, then `pledge: serving. SSH agent socket:` with a path under `$R/run`. **Stop** if it does not say that it serves |
| 8 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | `person: not set` and `broker: not configured`: nothing is set up in this directory |
| 9 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | **To see**: the lines of keys, if any, that the holder lists and pledge did not make here (`not-own`): the person's own pledge's. The script counts them and never touches one |
| 10 | `env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/bundle.pledge --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with the terminal as its input. Before that it says what to look at. The command prints `One-time code (it is not shown):`: type the code, then return. Then a window named `pledge` opens, which pledge closes by itself after 60 seconds. Its title is `set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection`, with `, and the VPN key` behind it for a bundle with a VPN and `, and preserve's backup key` for one with a backup. Its labels are `site, person, broker, TLS root, approvals CA, SSH CA`, then `, VPN client CA` for a bundle with a VPN and `, preserve's backup key logs in as, backup host key` for one with a backup. Its buttons are `Go on to the touch` and `Decline`. While it is up the script asks two things, one at a time: the title (answered without a click anywhere, which shows that the terminal kept the keyboard) and the labels. After two `y` it says to press `Go on to the touch`, after anything else `Decline`, and nothing is made. An answer that arrives after the window ended is a difference. After the press the key holder's own prompt comes (touch, or the login password), and after the setup the script asks whether it did. Nothing is asked on the terminal of `pledge serve`: no `Allow? [y/N]`. The command then says `pledge is set up for $PERSON at the site $SITE.`, `Send this file to the administrator: $R/$PERSON-$SITE.enrolment` (**not** to be sent), a line with `IdentityAgent "` and the path of the SSH agent socket (**to see**: the Mac may word the directory by its real path), and `To register pact with Claude Code, run:`. **To see**: `The site has pinned the release` and the release, where the site pins another than the package's; and the fingerprints of the bundle's anchors, which the script reads from the bundle: **compare them with what the administrator published**, which no script can. **Stop** if the setup does not end with status 0 or does not say this |
| 11 | `ls -l $R/$PERSON-$SITE.enrolment` | one file, mode `-rw-------`: public keys and, for a bundle with a VPN, the signing request over the VPN key; no secret |
| 12 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | `person: $PERSON`, `site: $SITE`, a line `broker:` (**to see**: it says whether pledge is connected; the site has not entered the keys, so it is refused there or not reached), and under `keys:` a line for each of `confirmed automatic delegation connection` with a fingerprint, `SHA256:` and 43 characters. A bundle with a VPN: a line `vpn:` with `no certificate taken yet`; no `vpn:` line for another |
| 13 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | four keys, each `usable`: two with `presence, usable` (confirmed and delegation: the holder asks for each signature) and two with `none, usable` (automatic and connection); for a bundle with a backup a fifth, preserve's bound key, with `none, usable`. A bundle with a VPN: a line `vpn     no certificate` under them. For a bundle with a backup the script compares the `backup_key` of the enrolment request with the key of the line beginning `bound` (`mac_backup_key_is_the_enrolled_bound_key`). Then it asks this run's `agent.sock` about that key (`agent-ask.pl`): it is not listed, a signature with it is refused without a dialog, and `pledge history` gives `only-over-bound-key-service` as the reason (`bound_key_not_on_agent_sock`) |
| 14 | `pgrep -fl pledge-key-holder` | two lines, one ending `pledge-key-holder asking` and one ending `pledge-key-holder automatic`: the keys were made by the holder's two roles |
| 15 | `find $R/state -type f` | **To see**: the files. `own-keys.json` is there. With a VPN exactly one line with `vpn/key.pk8` (the VPN key, in pledge's file as the operator decided on 2026-12-06), and none without |
| 16 | `grep -rl 'PRIVATE KEY' $R/state` | no output, exit 1: no file of the state directory holds a private key in text |
| 17 | `ls -ld $R/state/vpn $R/state/vpn/key.pk8` | with `--vpn`: the directory `drwx------` and the key `-rw-------`. Without: nothing to look at |
| 18 | `$PLEDGE history --verify --state-dir $R/state --socket-dir $R/run` | four entries `key-created` (five for a bundle with a backup), one `setup`, with a VPN one `vpn-key-created` and no other, and `the record verified` |
| 19 | `$PLEDGE keys retire $FINGERPRINT --state-dir $R/state --socket-dir $R/run` | for each key that is this run's own, one after the other: the script says what the prompt must name, `retire the key` and the fingerprint, `(it is deleted)`; the key holder asks a touch or the password with that prompt. Then no output and exit 0. Four keys are retired, five for a bundle with a backup |
| 20 | `$PLEDGE keys retire vpn --state-dir $R/state --socket-dir $R/run` | with a VPN: the key holder's prompt names `retire the VPN key for the site $SITE (it is deleted)`; then `the VPN key is deleted` and, for a profile, `in System Settings` (no profile was written: no certificate was taken), and that an administrator is to be told. Without a VPN: nothing to do |
| 21 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | no key of this run is listed and no `vpn` line |
| 22 | `ls -A $R/state/vpn` | with a VPN: no output (the directory stays, empty) or `No such file or directory`; a file named is something of the VPN key left, and the run stops with the directory kept. Without a VPN: nothing to look at |
| 23 | `sleep 2; pgrep -fl pledge-key-holder` | the script has ended `pledge serve` first. Then no line: a holder ends when the last connection to it ends. **To see**: any line left; with the package installed its launch agent's `pledge serve` holds both holders' connections, so the two lines of `asking` and `automatic` are that one's |
| 24 | `rm -r $R` | no output |

## What it leaves

A Mac as it was, and a record. The keychain has no key of this run: they are
retired in step 19 and the VPN key's file is deleted in step 20. A run that stops
after step 6 retires what it made, ends its `pledge serve` and removes `$R`
itself (it starts `pledge serve` again for this, and the key holder asks for each
key); `--undo` does the same for a run that could not, and says `STILL THERE`
where a key is left. A key that is left is never taken away by hand in the
keychain: `--undo` again.

## What this page does not show

- **That the site accepts the enrolment, or that the VPN certificate comes
  back.** The enrolment is not sent. The certificate and the profile are the
  VPN checks M1 to M8 of
  [`vpn-profiles-on-a-mac`](../adr/vpn-profiles-on-a-mac.md), with a site that
  signs: [`vpn-on-a-mac.md`](vpn-on-a-mac.md), after this page.
- **Everything about the window.** The run asks about its title and labels and
  that the terminal keeps the keyboard. The values below the labels, the
  sentence about the touch, the buttons' places and what each button does are
  the window's own run
  ([`dialog-for-a-mac.md`](dialog-for-a-mac.md), "The window with pledge's own
  code, one run").
- **A setup again** (the same bundle, the keys kept), and what a person does
  after it: the package starts `pledge serve` as a job of `launchd`
  ([`package-on-a-mac.md`](package-on-a-mac.md), steps 15 to 20).
