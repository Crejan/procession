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

It takes the bundle and what else it needs as arguments, so that it runs against
any site's broker: the first site is dai. The administrator makes the bundle and
sends the one-time code by another channel
([`../../../doc/a-persons-approval-keys.md`](../../../doc/a-persons-approval-keys.md),
section 1); this run uses a bundle that is meant for it, and **makes the person's
keys for real in the holder**, which the last steps retire. **Nothing is sent to
the site**: the enrolment file this run makes lies in its directory and is
deleted with it, so the site never hears of these keys. The same bundle and code
can be used again for a setup that is kept, as long as the bundle has not
expired and no enrolment was taken for it.

One script runs the page and writes the record,
[`../mac/hand-test/setup-run.sh`](../mac/hand-test/setup-run.sh); this page says
what each step runs and shows. Run it from `crates/p-ledge/mac`, on the commit the
package was made for:

```
sh hand-test/setup-run.sh --bundle FILE --person NAME --site SITE --tag TAG [--broker HOST:PORT] [--vpn]
sh hand-test/setup-run.sh --undo
sh hand-test/setup-run.sh --check-pages
```

`FILE` is the absolute path of the bundle (letters, digits and `. _ / @ + -`
only: copy it if it lies elsewhere), `NAME` and `SITE` whom it is for and which
site, as the administrator named them, `TAG` the release whose package is
installed, `HOST:PORT` the broker's address as the administrator gave it, and
`--vpn` says that the bundle has a VPN. **The one-time code is no argument**: the
script runs `pledge setup`, which asks for it at the terminal and does not show
it; type it there. A pledge other than the package's is named with `--pledge
PATH`, also for `--undo`.

The record goes to `~/procession-archives/hand-checks/`; the last line the script
prints is its path, to send back. It holds the person, the site, the broker, the
anchors' and the keys' fingerprints and the team's identifier, and no secret.

It is valid for the commit the package was made for: the record has the date,
`sw_vers` and what each step showed. Where a step shows something else than it
says, the script writes down the whole line and goes on, unless the step says
stop. A step marked **to see** has no known answer.

## The values and the state directory

```sh
PLEDGE=/usr/local/bin/pledge
BUNDLE=...
PERSON=...
SITE=...
TAG=...
BROKER=...
HOLDER_ID=de.c-it-work.procession.pledge.holder
R=$(mktemp -d /tmp/pledge-setup.XXXXXX)
mkdir -p $R/state $R/run
chmod 700 $R $R/state $R/run
```

`$R` is the state directory and the socket directory of this run: the person's
own pledge is not touched, and it never retires a key that its own `pledge keys
list` does not call its own (the holder lists every key of its group, and the
person's own pledge's keys among them are `not-own` here). `pledge setup` is run
with `PATH=/usr/bin:/bin:/usr/sbin:/sbin`, so that it does not find `claude` and
does not register `pact` with it: the script refuses to start where one is there.

## The steps

| | Command | What to see |
|---|---|---|
| 1 | `$PLEDGE --version` | `pledge ` and the version, then `(release` the tag, `built from` the commit's twelve characters. **Stop** if it is another release |
| 2 | `codesign --verify --strict --verbose=2 $PLEDGE` | `valid on disk` and `satisfies its Designated Requirement`. **Stop** if not |
| 3 | `codesign --display --verbose=4 $PLEDGE` | `Identifier=de.c-it-work.procession.pledge`, `flags=0x10000(runtime)` and a `TeamIdentifier=`. **To see**: the team, in the record. **Stop** if the identifier is another |
| 4 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `program =` and the path of the program inside the holder bundle in `/usr/local/libexec/pledge`. **Stop** at `Could not find service`: the installer loads the service only for the person logged in at the console; log out and in again |
| 5 | `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | as step 4 |
| 6 | `cp $BUNDLE $R/bundle.pledge; chmod 600 $R/bundle.pledge` | no output: the bundle is copied, so that the enrolment file is written beside the copy and the Downloads folder stays as it is |
| 7 | `$PLEDGE serve --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with its input from the script: what it asks the script answers, and only a question it has checked. No `config.json` is there. Expect `pledge: use these directories with every command:`, then `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, then `pledge: serving. SSH agent socket:` with a path under `$R/run`. **Stop** if it does not say that it serves |
| 8 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | `person: not set` and `broker: not configured`: nothing is set up in this directory |
| 9 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | **To see**: the lines of keys, if any, that the holder lists and pledge did not make here (`not-own`): the person's own pledge's. The script counts them and never touches one |
| 10 | `env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/bundle.pledge --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with the terminal as its input. It prints `One-time code (it is not shown):`: type the code, then return. Then `pledge serve` asks, and the script shows the question and answers it: `Allow? [y/N]` after `pledge: presence check` and a first line `set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection`, with `, and the VPN key` at its end for a bundle with a VPN, and under it, each on a line of its own, `site: $SITE`, `person: $PERSON`, `broker:` (the broker's address and `(TLS name`, as `--broker` gave it, if given), `TLS root:`, `approvals CA:`, `SSH CA:`, and `VPN client CA:` for a bundle with a VPN and for no other. The answer is `y` only for a question that says all this, else `n`, and nothing is made. **The anchors are the one thing the script cannot check**: compare the three fingerprints in the record with what the administrator published. After the `y` the key holder's own prompt comes (touch, or the login password): that is the person's. The command then says `pledge is set up for $PERSON at the site $SITE.`, `Send this file to the administrator: $R/$PERSON-$SITE.enrolment` (**not** to be sent), a line with `IdentityAgent "` and the path of the SSH agent socket (**to see**: the Mac may word the directory by its real path), and `To register pact with Claude Code, run:`. **To see**: `The site has pinned the release` and the release, where the site pins another than the package's. **Stop** if the setup does not end with status 0 or does not say this |
| 11 | `ls -l $R/$PERSON-$SITE.enrolment` | one file, mode `-rw-------`: public keys and, for a bundle with a VPN, the signing request over the VPN key; no secret |
| 12 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | `person: $PERSON`, `site: $SITE`, a line `broker:` (**to see**: it says whether pledge is connected; the site has not entered the keys, so it is refused there or not reached), and under `keys:` a line for each of `confirmed automatic delegation connection` with a fingerprint, `SHA256:` and 43 characters. A bundle with a VPN: a line `vpn:` with `no certificate taken yet`; no `vpn:` line for another |
| 13 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | four keys, each `usable`: two with `presence, usable` (confirmed and delegation: the holder asks for each signature) and two with `none, usable` (automatic and connection). A bundle with a VPN: a line `vpn     no certificate` under them |
| 14 | `pgrep -fl pledge-key-holder` | two lines, one ending `pledge-key-holder asking` and one ending `pledge-key-holder automatic`: the keys were made by the holder's two roles |
| 15 | `find $R/state -type f` | **To see**: the files. `own-keys.json` is there. With a VPN exactly one line with `vpn/key.pk8` (the VPN key, in pledge's file as the operator decided on 2026-12-06), and none without |
| 16 | `grep -rl 'PRIVATE KEY' $R/state` | no output, exit 1: no file of the state directory holds a private key in text |
| 17 | `ls -ld $R/state/vpn $R/state/vpn/key.pk8` | with `--vpn`: the directory `drwx------` and the key `-rw-------`. Without: nothing to look at |
| 18 | `$PLEDGE history --verify --state-dir $R/state --socket-dir $R/run` | four entries `key-created`, one `setup`, with a VPN one `vpn-key-created` and no other, and `the record verified` |
| 19 | `$PLEDGE keys retire $FINGERPRINT --state-dir $R/state --socket-dir $R/run` | for each key that is this run's own, one after the other: no output and exit 0. pledge serve may ask `retire the key` and the fingerprint, `(it is deleted)`: the script answers `y` only for the key it is retiring. The holder asks a touch or the password itself for a key that asks. Four keys are retired |
| 20 | `$PLEDGE keys retire vpn --state-dir $R/state --socket-dir $R/run` | with a VPN: `retire the VPN key` and the site may be asked by pledge serve or the holder; then `the VPN key is deleted` and, for a profile, `in System Settings` (no profile was written: no certificate was taken), and that an administrator is to be told. Without a VPN: nothing to do |
| 21 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | no key of this run is listed and no `vpn` line |
| 22 | `ls -A $R/state/vpn` | with a VPN: no output (the directory stays, empty) or `No such file or directory`; a file named is something of the VPN key left, and the run stops with the directory kept. Without a VPN: nothing to look at |
| 23 | `sleep 2; pgrep -fl pledge-key-holder` | the script has ended `pledge serve` first. Then no line: a holder ends when the last connection to it ends. **To see**: any line left; with the package installed its launch agent's `pledge serve` holds both holders' connections, so the two lines of `asking` and `automatic` are that one's |
| 24 | `rm -r $R` | no output |

## What it leaves

A Mac as it was, and a record. The keychain has no key of this run: the four are
retired in step 19 and the VPN key's file is deleted in step 20. A run that stops
after step 6 retires what it made, ends its `pledge serve` and removes `$R`
itself (it starts `pledge serve` again for this, with the same answers only to
the retire questions); `--undo` does the same for a run that could not, and says
`STILL THERE` where a key is left. A key that is left is never taken away by hand
in the keychain: `--undo` again.

## What this page does not show

- **That the site accepts the enrolment, or that the VPN certificate comes
  back.** The enrolment is not sent. The certificate and the profile are the
  VPN checks M1 to M8 of
  [`vpn-profiles-on-a-mac`](../adr/vpn-profiles-on-a-mac.md), with a site that
  signs: [`vpn-on-a-mac.md`](vpn-on-a-mac.md), after this page.
- **Questions in a window.** The setup's question is asked on `pledge serve`'s
  terminal ([`../SPEC.md`](../SPEC.md), section 4); where `pledge serve` asks
  nothing there, step 10 says so.
- **A setup again** (the same bundle, the keys kept), and what a person does
  after it: the package starts `pledge serve` as a job of `launchd`
  ([`package-on-a-mac.md`](package-on-a-mac.md), steps 15 to 20).
