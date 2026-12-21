# The first approval on a Mac: pledge, its key holder's services and its dialog, by hand

*Runbook.*

A hand check for the owner, on their own Mac, in Terminal windows of the
logged-in session (not over `ssh`, where the GUI session's services are not
reached), with the network up (a signature takes a timestamp). It is the first
time `pledge serve` reaches the signed key holder
([`holder-for-a-mac.md`](holder-for-a-mac.md)) over XPC and starts the dialog
program with its window ([`dialog-for-a-mac.md`](dialog-for-a-mac.md)), and the
first time a request is approved by a touch: everything before it ran against
stand-ins. It is **built, not run**: nothing of this page has run on a Mac.

It is the second half of the operator's hand test
([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md),
"The pieces to build, in order", 8): first
[the first signed run](holder-for-a-mac.md#the-first-signed-run), then this page,
on the same commit. A Stop in the first signed run ends both.
[One script](#the-run-as-one-script) runs the two and writes the record; the
two pages say what each step runs and shows.

It is valid for the commit it ran on: record the date, `git rev-parse HEAD`,
`sw_vers` and what each step showed. Where a step shows something else than
it says, write down the whole line and go on, unless the step says stop. A step
that builds, signs, loads or copies also says stop where it fails: nothing after
it could run. A step marked **to see** has no known answer.

What the run uses, and why:

- **A state directory and a socket directory of its own**, named on every
  command: the person's own pledge is not touched.
- **The key holder as a service**, from `mac/build/`: its two launch agents are
  bootstrapped before pledge starts and booted out at the end. The holder
  identifier is the one fixed for hand checks, `$CALLER_ID.holder`, with its
  profile. An item of the keychain is given only to a holder of the same team
  and holder identifier, so the keys of this run never reach a person's keys,
  and its last steps remove them.
- **pledge signed under `CALLER_ID`**, the one identifier the holder answers,
  with the hardened runtime. The release's identifiers are not fixed yet.
- **A signed copy of the dialog program in a directory of root's.**
  `pledge serve` starts only a program that root owns, in directories that
  root owns (`../SPEC.md`, section 8). Two commands of this run need `sudo` for
  that, and one removes the copy at the end.
- **A stand-in for a service and its agent**, `ask-pledge`
  ([`../examples/ask-pledge.rs`](../examples/ask-pledge.rs)): it signs a call
  with the agent's key of a bundle, wraps it into a request signed by a
  service key made for this run, submits it on `service.sock` and verifies
  the approval with `ssh-keygen`. It holds no key of the person.

At no step may the keychain show a dialog for `pledge-key-holder`. Before
`codesign` uses the identity's key the keychain may ask for its password, or may
not. If asked: **Allow**, never Always Allow. Where it does not ask, the record
says `no prompt`. No step depends on which of the two happens.

No step of this run notarizes anything: the holder's requirement on pledge does
not ask for it (the ADR, Q1, decided a).

## Before the run

Each of these once, before the first step.

### In the developer account

The holder starts only with a profile for its identifier, so one identifier
serves every hand check on this Mac: choose `CALLER_ID` once, in reverse-DNS
form (letters, digits, dots and hyphens), for example `de.example.pledge-hand`,
and use the same in every run. The account's pages are described as the ADR's
author knew them; where a name on a page differs, take the choice that fits and
write down its name, and where none fits, stop and send the page's words to the
mayor.

1. In a browser, `https://developer.apple.com/account`, signed in as the
   Account Holder or an Admin of the team whose Developer ID Application
   identity signs pledge: Certificates, Identifiers & Profiles, Identifiers,
   the `+` button. App IDs, Continue; type App, Continue. Description
   `pledge holder hand checks`; Bundle ID: Explicit, your `CALLER_ID` followed
   by `.holder`, typed out. Tick no capability. Continue, Register. The list
   shows it behind the team's ten characters; **stop** if those are not the
   team's identifier.
2. Profiles, the `+` button. Under Distribution: Developer ID (macOS, if a
   platform is asked), Continue. App ID: the one of 1, Continue. Certificate:
   the Developer ID Application certificate whose name and expiry date are those
   of the identity that `security find-identity -v -p codesigning` lists,
   Continue. Name `pledge holder hand checks`; Generate, Download. A file ending
   in `.provisionprofile` is in the Downloads folder; its full path is
   `PROFILE`.

### On the Mac

3. In Terminal, `security find-identity -v -p codesigning`: a line with the
   40 hex digits of an identity named `Developer ID Application:`, with the
   team's ten characters in parentheses at the end of its name. Those digits
   are `IDENTITY`, those characters `TEAM`.
4. `xcrun --find swiftc` prints a path (the Command Line Tools), and
   `cargo --version` names a version, 1.91 or later.
5. The checkout of procession is at the commit the run is for and clean: in it,
   `git rev-parse HEAD` prints that commit, `git status --porcelain` prints
   nothing.
6. A Mac on which an earlier build of the holder made keys does steps 42 and 43
   of [that page's section](holder-for-a-mac.md#a-mac-whose-earlier-build-made-keys)
   first.
7. A finger is at hand that is not enrolled for Touch ID, and the login
   password.

## The run as one script

[`../mac/hand-test/run.sh`](../mac/hand-test/run.sh) runs the first signed run
and then this page, in one Terminal window of the logged-in session, from the
root of the checkout:

```
sh crates/p-ledge/mac/hand-test/run.sh
```

- **It takes no value.** The run is for the commit of the checkout, which it
  shows. `TEAM` and `IDENTITY` it takes from the `Developer ID Application`
  identity of the keychain; `CALLER_ID` and the profile it reads from the
  downloaded profile for hand checks (macOS may ask whether Terminal may access
  the Downloads folder). Where there are several of one, one question asks for
  its number; where none is found, it asks for the value.
- **It checks** before any step: the commit and a clean checkout, a session at
  the Mac, the identity, the tools, the network, that pledge builds, and that
  nothing is left of an earlier run or an earlier build. If one fails it says
  `NOT DONE: nothing was run`.
- **It waits** before each step that needs the person and says what to do:
  touch, Use Password, Cancel, lock the screen, a button of the window. Then it
  asks what was seen: `y` where it was so, otherwise the words; an empty
  answer is asked again, and what was typed before a question is dropped.
  Where it asks whether a dialog came, it takes `no` or `yes` and nothing else,
  and after `yes` the dialog's whole text with the program and the keychain it
  names. It asks for the password of `sudo` through `sudo` itself. It waits for no prompt of
  `codesign`, and asks once at the end at which steps one came.
- **It runs `pledge serve` itself**: its questions are asked in its window,
  where the script cannot press a button, so the step says what to press and
  the script asks what the window showed. Where a step names another terminal,
  the script runs that command itself; in step 29 it ends the dialog program 10
  seconds after the request is submitted.
- **It stops** where a step says stop, and on Ctrl-C. After a stop and after
  the last step it undoes what the run made: it retires the run's keys (a touch
  for each key that asks), deletes what the steps planted, boots the agents out
  and removes the copy under `/usr/local/libexec` (`sudo` again), the run's
  directories, the signed pledge and `build/`.
- **It ends only what it made, and goes beside the installed package.** Of the key holders and services of the account it
  ends the holder that runs the program of its own `build/` and boots out a service only where `launchctl print` says that
  it runs that program; a holder or a service of the installed package, or of another checkout, is left as it is, and a
  holder of the package that runs (its `pledge serve` keeps it) does not stop the run: the check before a run and the steps
  that expect no holder look for the program of the run's own build. Nothing of the person's approvals is paused. While it
  lasts, the person's own requests are left alone: a touch at a prompt of the package's approves that request. It refuses
  `de.c-it-work.procession.pledge`, the release's identifier, as CALLER_ID, and `--undo` refuses to run from another
  checkout than the run's.
- **Where it cannot remove a key**, it keeps what is needed to retire it and
  says `STILL THERE`. Then, from the root of the checkout,
  `sh crates/p-ledge/mac/hand-test/run.sh --undo`, until it says that nothing is
  left. A new run refuses until then.
- **The record** is one file, `$HOME/procession-archives/hand-checks/first-approval-<UTC time>.log`:
  the commit, `sw_vers`, the values, each step with its command, what it
  printed, and `as expected`, the line that differs, or what was seen. The
  script's last line is its path. **Send that file back.** It holds the team's
  identifier and the identity's hash, and no secret.
- **It ends** with status 0 where every step was as expected or to see, 1 where
  a step differed, the run stopped or something is left, 2 where it could not
  start.

The steps below are also the way by hand, in zsh.

### The first signed run limited to the steps a change owes

```
sh crates/p-ledge/mac/hand-test/run.sh --steps 20,21,22
```

Where the key holder's code changed since a whole run, only the steps that show the changed files are owed again. The table
[`holder-steps.table`](../mac/hand-test/holder-steps.table) says which steps show each file of the holder's paths; a file it
does not name is shown by the whole run alone. `--steps` takes the steps of that table, with commas between and in the order
of the first signed run, and runs: the setup they need (1, 1a, 5, B and 10 to 12: build, sign, load the agent, the two
keys), the named steps, and the undo (40, 41, 44 to 46), and nothing of this page. The values, the checks before a run, the
exit codes and the way it ends only what it made are those of the whole run. The record is
`$HOME/procession-archives/hand-checks/holder-steps-<UTC time>.log`; its line `steps: 20,21,22` names it, and it has no
heading of a whole run. `ci/hand-test/session.sh` counts it for the key holder only on top of a whole record, for the files that
changed since, and says in its list which steps are owed, the command, and the minutes of a person (an estimate: six for the
signatures, the keys and their removal, one for each step). `--check-pages` holds the table's steps to the rows of the first
signed run.

## Steps 24, 28, 29 and 30a alone, against the installed package

The same four steps with the `pledge`, the key holder and the dialog program
that the release's package installed
([`package-on-a-mac.md`](package-on-a-mac.md), its parts `install` and
`checks`), for a change in how pledge runs its dialog program or speaks to the
holder, and for step 30a in what a withdrawal does to a request that waits. From
the root of any checkout of this repository that has the release's commit:

```
sh crates/p-ledge/mac/person/installed-approval.sh
```

That one command is the person's. Before anything is made it reads the installed
`pledge --version` (the release and the commit it was built from), every running
`pledge serve` with its account, start and command (a serve of this account on a
state directory under a temporary directory is a leftover of an earlier run: it
refuses and names it), the package's two holder services, and the names in this
account's state directory, and it says in words which case this is: a state of the
release before `own-keys.json` with its own serve running (the run goes beside it
and touches nothing of it), the package's own state, or no state. It stops at the
first line that differs. Where a holder service is not loaded it says not to log
out and in while a serve of the release before runs: a new login starts the
package's serve, which waits for the old one. It then makes a clone of the
repository that shares its objects, at the commit the installed pledge was built
from, in a new directory under the temporary directory, and runs
`sh hand-test/run.sh --installed` there: the checkout of the person is not
switched, not built in and may be dirty. At every end, Ctrl-C included, it undoes
what `run.sh` left (`run.sh --undo` of the same clone), removes the clone, reads
the serves again and compares them with the first reading (the same serves, none
more), and prints the path of `run.sh`'s record and of its own log,
`$HOME/procession-archives/hand-checks/installed-wrapper-<UTC time>.log`. A prompt
or window that the run did not announce comes from a serve of the person's own and
is theirs to answer as always. `--steps` goes through to `run.sh`. The site's name
in `config.json` and the package's serve service are not read there: they are
`site-account.sh check` of the same directory. The clone's cold build of
`ask-pledge` took 35 seconds on a 24-core Linux guest; not measured on a Mac. The
rest of this section is what `run.sh --installed` itself does, from the root of the
checkout of the release's commit (`sh crates/p-ledge/mac/hand-test/run.sh --installed`).

- **It signs nothing, installs nothing and takes no value.** It builds
  `ask-pledge` alone. It stops before anything is made where the package is not
  installed, its services are not loaded, the installed pledge is not built from
  the checkout's commit, or a window of pledge is open.
- **It makes what the steps need** as steps 16 to 18, 21 and 22 do, in a
  state directory and a socket directory of its own: three keys (a touch each)
  and a delegation (`Go on to the touch`, then a touch). Nothing is asked about
  these.
- **The keys lie in the person's own group of the keychain**, since the holder
  is the release's. At its end it retires the keys this run made (a touch each)
  and no other: a key that `pledge keys list` calls `not-own` is never touched.
- **What is left** it says as `STILL THERE`; then
  `sh crates/p-ledge/mac/hand-test/run.sh --undo`. The record is
  `$HOME/procession-archives/hand-checks/installed-approval-<UTC time>.log`.
- **`--steps`** runs only those named, as the hand session does for what it owes:
  `--steps 30a`, or `--steps 24,28,29`.
- The person is needed for about six minutes, three for step 30a alone
  (estimates; not measured on a Mac).

Its values, and its stand-in service and `config.json`, which names neither a
holder nor a dialog program since the package's `pledge` has both built in:

### The values against the installed package

```sh
REPO=$PWD
PERSON=tester
HOLDER_ID=de.c-it-work.procession.pledge.holder
LIB=/usr/local/libexec/pledge
P=/usr/local/bin/pledge
A=$REPO/target/release/examples/ask-pledge
R=`mktemp -d`
```

### The stand-in service against the installed package

```sh
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/host
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/svc
ssh-keygen -q -s $R/host -I svc -n probe@mac.example -V 20200101Z:20990101Z -O clear $R/svc.pub
mkdir -m 700 $R/state
HOSTKEY=`cut -d' ' -f1,2 $R/host.pub`
printf '{"person":"%s","hosts":[{"host":"mac.example","key":"%s"}]}\n' $PERSON "$HOSTKEY" > $R/state/config.json
chmod 600 $R/state/config.json
```

## The values, the builds and the signatures

From the root of the checkout. The first terminal is the one `pledge serve`
runs in. The four `...` are the owner's:

```sh
REPO=$PWD
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name
CALLER_ID=...   # the identifier chosen for hand checks, as above
PROFILE=...     # the full path of the profile downloaded for the App ID $CALLER_ID.holder
HOLDER_ID=$CALLER_ID.holder
DIALOG_ID=$CALLER_ID.dialog
PERSON=tester
LIB=/usr/local/libexec/pledge-first-approval
R=`mktemp -d`
M=$REPO/crates/p-ledge/mac
P=$REPO/target/release/pledge
A=$REPO/target/release/examples/ask-pledge
HAPP=$M/build/pledge-key-holder.app
H=$HAPP/Contents/MacOS/pledge-key-holder
HENT=$M/build/pledge-key-holder.entitlements
W=$M/build/pledge-dialog
LOG=$M/build/pledge-key-holder.log
```

| | Command | What to see |
|---|---|---|
| 1 | `cargo build --release -p p-ledge --bins --examples` | `Finished`; `$P` and `$A` are there. This is the first build on a Mac of pledge's own calls into libxpc and Security.framework. **Stop** if it fails. Against the installed package only `cargo build --release -p p-ledge --example ask-pledge` |
| 2 | `make -C $M clean && make -C $M program TEAM_ID=$TEAM CALLER_ID=$CALLER_ID PROFILE=$PROFILE && make -C $M dialog agent HOLDER_ID=$HOLDER_ID` | the `swiftc` lines of the holder and the dialog program, `wrote build/pledge-key-holder.app and build/pledge-key-holder.entitlements`, and `wrote` with the names of the two property lists and of `get-task-allow.plist`; no error. **To see:** whether the compiler warns. **Stop** if it fails |
| 3 | `codesign --force --options runtime --timestamp --entitlements $HENT --sign $IDENTITY $HAPP` | `replacing existing signature` after the path, with the keychain's prompt before it if asked. **Stop** if it fails |
| 4 | `codesign --force --options runtime --timestamp --identifier $DIALOG_ID --sign $IDENTITY $W` | as 3. **Stop** if it fails |
| 5 | `codesign --force --options runtime --timestamp --identifier $CALLER_ID --sign $IDENTITY $P` | as 3: pledge is signed as the holder's caller. **Stop** if it fails |
| 6 | `codesign --verify --strict --verbose=2 $HAPP $W $P` | for each of the three `valid on disk` and `satisfies its Designated Requirement`. **Stop** if one is not |
| 7 | first `ls -d /usr/local/libexec`, and write down whether it is there; then `sudo mkdir -p $LIB && sudo install -o root -g wheel -m 0755 $W $LIB/` | the password of `sudo`, if it asks; the second command prints nothing. **Stop** if it fails |
| 8 | `ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-dialog` | four lines, each owned by `root` and with no `w` for group or others (`drwxr-xr-x`, `-rwxr-xr-x`). **Stop** if one is not: `pledge serve` would refuse it, and say which |
| 9 | `codesign --verify --strict $LIB/pledge-dialog` | no output: the copy carries its signature |

## The stand-in service and `config.json`

```sh
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/host
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/svc
ssh-keygen -q -s $R/host -I svc -n probe@mac.example -V 20200101Z:20990101Z -O clear $R/svc.pub
mkdir -m 700 $R/state
HOSTKEY=`cut -d' ' -f1,2 $R/host.pub`
printf '{"person":"%s","hosts":[{"host":"mac.example","key":"%s"}],"key_holder_service":"%s","dialog":"%s/pledge-dialog"}\n' $PERSON "$HOSTKEY" $HOLDER_ID $LIB > $R/state/config.json
chmod 600 $R/state/config.json
typeset -p REPO PERSON HOLDER_ID LIB R M P A H LOG
```

The three `ssh-keygen` lines make a host key and a service key that the host
key certifies as `probe` on `mac.example`; `config.json` names that host key,
the person, the holder's identifier and the dialog program. The last line prints
lines that begin with `typeset`: paste them into a second terminal, which then
has the same values.

| | Command | What to see |
|---|---|---|
| 10 | `cat $R/state/config.json` | one line of JSON with `person`, `hosts`, `key_holder_service` with the holder identifier, and `dialog` under `/usr/local/libexec/pledge-first-approval/` |

## The agents and the start

| | Command | What to see |
|---|---|---|
| 11 | `launchctl bootstrap gui/$(id -u) $M/build/$HOLDER_ID.asking.plist`, `launchctl bootstrap gui/$(id -u) $M/build/$HOLDER_ID.automatic.plist`, then `launchctl print gui/$(id -u)/$HOLDER_ID.asking` and `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | the two bootstraps print nothing; each print has among its lines `state = not running` and `program = ` with the path of `$H`. **Stop** if a bootstrap fails or a job is not there |
| 12 | first terminal: `$P serve --state-dir $R/state --socket-dir $R/run` | `pledge: use these directories with every command:`, `pledge: the keys are held by the key holder that config.json names, and a presence check is its prompt.` and the rest of that line, then `pledge: serving. SSH agent socket:` with a path under `$R/run`. No prompt, no dialog. **Stop** if `pledge serve` ends or never says that it serves; its line says why: `key_holder_service needs a pledge signed by a team`, or `key_holder_service in config.json:` with the service's name and one of `the key holder service is not there`, `the key holder does not satisfy its requirement`, `the key holder closed the connection before the version reply`, `the key holder speaks no version of the protocol: no reply within 10 s`, or `dialog in config.json:`. The holder's own lines are not on pledge's terminal: `tail -n 5 $LOG`. **To see:** where the holder refuses itself or its caller, which of these pledge says, and how often the holder's line then stands in `$LOG`. Against the installed package the line about the keys is `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, and the script stops without it |
| 13 | second terminal: `pgrep -fl "^$H"`, then `tail -n 2 $LOG` | two lines, both with `$H`, one ending in `asking` and one in `automatic`: one process for the keys that ask, one for the others. In the log twice `serving a caller that passed as pledge` |
| 14 | `$P status --state-dir $R/state --socket-dir $R/run` | `person: tester`, `broker: not configured`, under `keys:` four lines that end in `none` |
| 15 | `ls $R/state` | among others `config.json` and `record.jsonl`, no `own-keys.json` yet (pledge writes it with the first key), and no `keys` directory: no key is in a file |

## The keys

Each `create` that makes a key raises one prompt of the system: a presence check
by the key holder that ends in no signature. Touch at each.

| | Command | What to see |
|---|---|---|
| 16 | `$P keys create delegation --state-dir $R/state --socket-dir $R/run`, touch | the prompt says `pledge (confirm): make the delegation key, for an agent's certificate (never offered on the SSH agent socket)`: write down its whole text. Then one line that begins `ecdsa-sha2-nistp256` and ends in `pledge delegation` |
| 17 | `$P keys create confirmed --state-dir $R/state --socket-dir $R/run`, touch | `pledge (confirm): make the confirmed key, for approvals the person was asked for (never offered on the SSH agent socket)`; then the line ending in `pledge confirmed` |
| 18 | `$P keys create automatic --state-dir $R/state --socket-dir $R/run`, touch | `pledge (confirm): make the automatic key, for approvals in mode automatic (never offered on the SSH agent socket)`; then the line ending in `pledge automatic` |
| 19 | `$P keys create confirmed --state-dir $R/state --socket-dir $R/run` | no prompt; `pledge keys: already-exists` |
| 20 | `$P keys list --state-dir $R/state --socket-dir $R/run` | three keys, each a line with its purpose, its fingerprint and its `ecdsa-sha2-nistp256` line, and under it `presence, usable` for `delegation` and `confirmed`, `none, usable` for `automatic`. No line says `not-own` or `ended` |
| 21 | `$P keys list --format json --state-dir $R/state --socket-dir $R/run > $R/keys.json; cat $R/state/own-keys.json` | the file pledge wrote the three keys down in: three entries, each with `public`, `purpose`, `protection` and `made` |

## A delegation

| | Command | What to see |
|---|---|---|
| 22 | `$P agents start --groups admins --service mac.example/probe=http://127.0.0.1:8443/mcp --output $R/bundle --state-dir $R/state --socket-dir $R/run`; in the window that opens press `Go on to the touch`; then touch | a window named `pledge` opens with the title `start an agent for tester` and the lines `groups` `admins`, `automatic up to` `open/none/none`, `ask up to` `secret/lasting/outage`, `valid` `28800 seconds` and `for` `probe on mac.example`, and two buttons, `Go on to the touch` and `Decline`; nothing is asked on the terminal of `pledge serve`. After the button the system's prompt says `pledge (delegation): issue a delegation for tester: 1 groups, valid 28800 seconds`. After the touch the second terminal says `pledge: delegation SHA256:` with the fingerprint and `valid until`. **To see:** one prompt, not two; and if `ssh-keygen` gives up before the touch, the command ends with `unavailable`: write down after how many seconds |

## Approvals

`ask-pledge` prints `submitted:` and then waits for pledge's answer. Its
options are the same at every step but the rating:

```sh
ask_pledge() { $A --socket $R/run/service.sock --bundle $R/bundle --service-key $R/svc --keys $R/keys.json --person $PERSON "$@"; }
```

| | Command | What to see |
|---|---|---|
| 23 | `ask_pledge --rating harmless` | `submitted: hand check of probe on mac.example, rated harmless`, then at once `approved: an automatic approval, verified with ssh-keygen`. No window, no prompt: the holder of the keys that do not ask signed |
| 24 | `ask_pledge --rating internal --param first=touch --deadline 600`, look, then touch | **the first approval with a touch.** The tool says `submitted:` and waits; the script asks about the window and the prompt while both are up, one thing at a time, and says when to touch. A window named `pledge` comes up with the title `an agent asks for this to be carried out` and the lines `person` (`tester`), `agent`, `service` (`probe on mac.example`), `action` (`hand check`), `parameter` (`first=touch`), `the agent's claim`, `exposure` (`internal`), `damage`, `disruption`, `deadline`, and its one button, `Decline`. With it the system's prompt says `pledge (approval): approve hand check of probe on mac.example`. After the touch both are gone and the tool says `approved: a confirmed approval, verified with ssh-keygen`. **To see:** which of the two is in front, whether the prompt covers the window's lines, and whether the prompt came before the window was up (it must not: write down what was seen) |
| 25 | `ask_pledge --rating internal`, then **Use Password** and the login password | `approved: a confirmed approval`: user presence is Touch ID or the password |
| 26 | `ask_pledge --rating internal`, then press `Decline` in the window | the prompt goes away with the window; `declined` |
| 27 | `ask_pledge --rating internal`, then **Cancel** at the prompt | the window goes away with the prompt; `declined` |
| 28 | `ask_pledge --rating internal --deadline 20`, touch nothing | after 20 seconds the window and the prompt go away by themselves; `expired` |
| 29 | `ask_pledge --rating internal --deadline 60`, and with the window and the prompt up, in a third terminal `pkill -f pledge-first-approval/pledge-dialog` (against the installed package `pkill -P $(pgrep -f "serve --state-dir $R/state ") -f libexec/pledge/pledge-dialog`, so that only the window of this run's `pledge serve` ends, not one of the person's own); touch nothing | the window is gone, and the prompt goes away at once without a touch; the tool says `refused: unavailable`; the first terminal says `pledge: the dialog program ended without an answer`. **Stop** if the prompt stays: a touch could then approve what no window shows |
| 30 | **to see:** `sleep 5; ask_pledge --rating internal --deadline 60`, lock the screen at once (Control-Command-Q), unlock after 15 seconds, touch | what the rules intend: nothing is refused for a locked screen, the prompt is asked again at the latest 5 seconds after the unlock, and the touch gives `approved`. Write down what the tool says, and whether the window was up behind the lock |
| 30a | `ask_pledge --rating internal --deadline 90`, and with the window and the prompt up, in a third terminal `$P agents list --state-dir $R/state --socket-dir $R/run` for the active delegation, then `$P agents withdraw SHA256:... --state-dir $R/state --socket-dir $R/run`; touch nothing | the tool says `submitted:` and waits; at the withdrawal the window and the prompt go away by themselves; the tool says `refused: delegation-withdrawn`. After the other steps, since nothing under that delegation is approved any more |
| 31 | `$P history --verify --state-dir $R/state --socket-dir $R/run` | three `event key-created`, the delegation (`delegation-issued`), then for each step from 23 on a line `request` with `approved`, `declined`, `expired` or `refused (unavailable)`, and before each that was asked a line `received`. The approved ones of mode `ask` name `key=confirmed`, the one of step 23 `key=automatic`; the line of step 29 has `why=the request's dialog could not be shown or broke: nothing is approved without it`. At the end `pledge: the record verified:`; no line `the record breaks` |

## Undo

| | Command | What to see |
|---|---|---|
| 32 | `$P keys list --state-dir $R/state --socket-dir $R/run`; then for each of the three fingerprints `$P keys retire SHA256:... --state-dir $R/state --socket-dir $R/run`, touch | one prompt for each: `pledge (delegation): retire the key` and the fingerprint with `(it is deleted)`, `pledge (approval): retire the key` for the confirmed key and, for the automatic key, `pledge (confirm): retire the key`. No output |
| 33 | `$P keys list --state-dir $R/state --socket-dir $R/run` | nothing. The holder's secret goes with its last key (shown by the tests with the fake; `security` cannot look into the holder's group) |
| 34 | first terminal: Control-C; then `pgrep -fl "^$H"` | `pledge serve` ends; the second command prints nothing: each holder ended with its last connection |
| 35 | `launchctl bootout gui/$(id -u)/$HOLDER_ID.asking`, `launchctl bootout gui/$(id -u)/$HOLDER_ID.automatic`, then `launchctl print gui/$(id -u)/$HOLDER_ID.asking` and `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | the bootouts print nothing; each print says that the service is not found |
| 36 | `sudo rm -r $LIB`; then, only where `/usr/local/libexec` was not there before step 7, `sudo rmdir /usr/local/libexec` | the copy is gone. Where something else has come to live there, the second command says `Directory not empty` and leaves it |
| 37 | `rm -r $R; rm $P $A; make -C $M clean` | the run's directory, the signed pledge and the Swift builds, with the holder's log, are gone |

Not in this run: `pledge setup` from a site bundle through the key holders
(it asks its question in the first terminal and then raises one prompt,
`pledge (confirm): set up pledge for ...`), a login with a shared key on the
SSH agent socket, the broker, a deadline that passes while the Mac sleeps,
and the release's package, its place for the holder and its identifiers.
