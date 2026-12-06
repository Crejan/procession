# The first approval on a Mac: pledge, its key holders and its dialog, by hand

*Runbook.*

**Not to be run on this build of the key holder**: the steps below have
`pledge serve` start the holder as its child over a socket, which the holder
for a Mac no longer takes ([`holder-for-a-mac.md`](holder-for-a-mac.md)). They
are to be written anew for the holder as a service
([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md),
"The pieces to build, in order", 7).

A hand check for the owner, on their own Mac, in Terminal windows of the
logged-in session (not over `ssh`), with the network up (a signature takes a
timestamp). It is the first time `pledge serve` starts the signed key holder
([`holder-for-a-mac.md`](holder-for-a-mac.md)) and the dialog program with its
window ([`dialog-for-a-mac.md`](dialog-for-a-mac.md)), and the first time a
request is approved by a touch: everything before it ran against stand-ins.
It is valid for the commit it ran on: record the date, `git rev-parse HEAD`,
`sw_vers` and what each step showed. Where a step shows something else than
it says, write down the whole line and go on, unless the step says stop. A
step marked **to see** has no known answer.

What the run uses, and why:

- **A state directory and a socket directory of its own**, named on every
  command: the person's own pledge is not touched.
- **Signed copies of the key holder and the dialog program in a directory of
  root's.** `pledge serve` starts only programs that root owns, in
  directories that root owns (`../SPEC.md`, section 8). Two commands of this
  run need `sudo` for that, and one removes the copies at the end.
- **Identifiers of this run.** The key holder is built to answer the program
  signed under `PLEDGE_ID`, which step 5 signs pledge under
  ([`holder-for-a-mac.md`](holder-for-a-mac.md), "Who it answers"; built, not
  shown). The release's identifiers for the three
  programs are not fixed yet. The keychain gives an item only to a build of
  the same team under the same identifier, so the keys of this run are of use
  to this run only, and its last steps remove them.
- **A stand-in for a service and its agent**, `ask-pledge`
  ([`../examples/ask-pledge.rs`](../examples/ask-pledge.rs)): it signs a call
  with the agent's key of a bundle, wraps it into a request signed by a
  service key made for this run, submits it on `service.sock` and verifies
  the approval with `ssh-keygen`. It holds no key of the person.

At no step may the keychain show a dialog for `pledge-key-holder`: every
dialog of the keychain below is for `codesign`.

## The values, the builds and the signatures

From the root of the checkout, in zsh. The first terminal is the one
`pledge serve` runs in.

```sh
REPO=$PWD
TEAM=...        # the ten characters in parentheses at the end of the identity's name
IDENTITY=...    # the 40 hex digits before that name in: security find-identity -v -p codesigning
HOLDER_ID=...   # in reverse-DNS form, for example de.example.pledge-key-holder-try
DIALOG_ID=...   # for example de.example.pledge-dialog-try
PLEDGE_ID=...   # for example de.example.pledge-try
PERSON=tester
LIB=/usr/local/libexec/pledge-first-approval
R=`mktemp -d`
P=$REPO/target/release/pledge
A=$REPO/target/release/examples/ask-pledge
H=$REPO/crates/p-ledge/mac/build/pledge-key-holder
W=$REPO/crates/p-ledge/mac/build/pledge-dialog
```

| | Command | What to see |
|---|---|---|
| 1 | `cargo build --release -p p-ledge --bins --examples` | `Finished`; `$P` and `$A` are there |
| 2 | `make -C crates/p-ledge/mac clean && make -C crates/p-ledge/mac program dialog TEAM_ID=$TEAM CALLER_ID=$PLEDGE_ID` | two `swiftc` lines; three warnings for keychain calls deprecated in macOS 10.10; no error |
| 3 | `codesign --force --options runtime --timestamp --identifier $HOLDER_ID --sign $IDENTITY $H` | the keychain asks for its password before the identity's key is used: **Allow**, never Always Allow; then `replacing existing signature` |
| 4 | `codesign --force --options runtime --timestamp --identifier $DIALOG_ID --sign $IDENTITY $W` | as 3 |
| 5 | `codesign --force --options runtime --timestamp --identifier $PLEDGE_ID --sign $IDENTITY $P` | as 3 |
| 6 | `codesign --verify --strict --verbose=2 $H $W $P` | for each of the three `valid on disk` and `satisfies its Designated Requirement` |
| 7 | `sudo mkdir -p $LIB && sudo install -o root -g wheel -m 0755 $H $W $LIB/` | the password of `sudo`; no output |
| 8 | `ls -ld /usr/local /usr/local/libexec $LIB $LIB/pledge-key-holder $LIB/pledge-dialog` | five lines, each owned by `root` and with no `w` for group or others (`drwxr-xr-x`, `-rwxr-xr-x`). **Stop** if one is not: `pledge serve` would refuse it, and say which |
| 9 | `codesign --verify --strict $LIB/pledge-key-holder $LIB/pledge-dialog` | no output: the copies carry their signatures |

## The stand-in service and `config.json`

```sh
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/host
ssh-keygen -q -t ed25519 -N '' -C '' -f $R/svc
ssh-keygen -q -s $R/host -I svc -n probe@mac.example -V 20200101Z:20990101Z -O clear $R/svc.pub
mkdir -m 700 $R/state
HOSTKEY=`cut -d' ' -f1,2 $R/host.pub`
printf '{"person":"%s","hosts":[{"host":"mac.example","key":"%s"}],"key_holder":"%s/pledge-key-holder","dialog":"%s/pledge-dialog"}\n' $PERSON "$HOSTKEY" $LIB $LIB > $R/state/config.json
chmod 600 $R/state/config.json
typeset -p REPO PERSON LIB R P A
```

The three `ssh-keygen` lines make a host key and a service key that the host
key certifies as `probe` on `mac.example`; `config.json` names that host key,
the person, and the two programs. The last line prints six lines that begin
with `typeset`: paste them into a second terminal, which then has the same
values.

| | Command | What to see |
|---|---|---|
| 10 | `cat $R/state/config.json` | one line of JSON with `person`, `hosts`, and `key_holder` and `dialog` under `/usr/local/libexec/pledge-first-approval/` |

## The start

| | Command | What to see |
|---|---|---|
| 11 | first terminal: `$P serve --state-dir $R/state --socket-dir $R/run` | `pledge: the keys are held by the key holder that config.json names, and a presence check is its prompt.` and the rest of that line, then `pledge: serving. SSH agent socket:` with a path under `$R/run`; the start also prints `pledge: use these directories with every command: ...`. No prompt, no dialog of the keychain. **Stop** at `key_holder in config.json:` or `dialog in config.json:` (the line says which path is not trusted and why), at `another process listens on the key holder's socket` (pledge's own check of the socket it made, by `LOCAL_PEERPID`, which no run on a Mac has shown yet), and at `the key holder speaks no version of the protocol` (the holder's own line above it says why it did not start: `makes and uses no key` is a signature of the holder that does not fit step 2's team, `the caller is not allowed:` a pledge that does not pass as step 2's `PLEDGE_ID` of that team). **To see:** the holders are started with an empty environment for the first time; write down any line of theirs |
| 12 | second terminal: `pgrep -fl pledge-key-holder` | two lines, both `$LIB/pledge-key-holder`: one process for the keys that ask, one for the others |
| 13 | `$P status --state-dir $R/state --socket-dir $R/run` | `person: tester`, `broker: not configured`, four lines of keys with `none` |
| 14 | `ls $R/state` | among others `config.json` and `record.jsonl`, no `own-keys.json` yet (pledge writes it with the first key), and no `keys` directory: no key is in a file |

## The keys

Each `create` raises one prompt of the system: a presence check by the key
holder that ends in no signature. Touch at each.

| | Command | What to see |
|---|---|---|
| 15 | `$P keys create delegation --state-dir $R/state --socket-dir $R/run`, touch | the prompt says `pledge (confirm): make the delegation key, for an agent's certificate (never offered on the SSH agent socket)`: write down its whole text. Then one line, `ecdsa-sha2-nistp256 AAAA... pledge delegation` |
| 16 | `$P keys create confirmed --state-dir $R/state --socket-dir $R/run`, touch | `pledge (confirm): make the confirmed key, for approvals the person was asked for (never offered on the SSH agent socket)`; then the line ending in `pledge confirmed` |
| 17 | `$P keys create automatic --state-dir $R/state --socket-dir $R/run`, touch | `pledge (confirm): make the automatic key, for approvals in mode automatic (never offered on the SSH agent socket)`; then the line ending in `pledge automatic` |
| 18 | `$P keys create confirmed --state-dir $R/state --socket-dir $R/run` | no prompt; `pledge keys: already-exists` |
| 19 | `$P keys list --state-dir $R/state --socket-dir $R/run` | three keys, each a line with its purpose, its fingerprint and its `ecdsa-sha2-nistp256` line, and under it `presence, usable` for `delegation` and `confirmed`, `none, usable` for `automatic`. No line says `not-own` or `ended` |
| 20 | `$P keys list --format json --state-dir $R/state --socket-dir $R/run > $R/keys.json; cat $R/state/own-keys.json` | the file pledge wrote the three keys down in: three entries, each with `public`, `purpose`, `protection` and `made` |

## A delegation

| | Command | What to see |
|---|---|---|
| 21 | `$P agents start --groups admins --service mac.example/probe=http://127.0.0.1:8443/mcp --output $R/bundle --state-dir $R/state --socket-dir $R/run`; in the first terminal type `y` and Enter; then touch | the first terminal asks `start an agent for tester: groups admins; automatic up to open/none/none, ask up to secret/lasting/outage; valid 28800 seconds; for probe on mac.example` and `Allow? [y/N]`. After the `y` the system's prompt says `pledge (delegation): issue a delegation for tester: 1 groups, valid 28800 seconds`. After the touch the second terminal says `pledge: delegation SHA256:... valid until ...`. **To see:** one prompt, not two; and if `ssh-keygen` gives up before the touch, the command ends with `unavailable`: write down after how many seconds |

## Approvals

`ask-pledge` prints `submitted:` and then waits for pledge's answer. Its
options are the same at every step but the rating:

```sh
ASK=($A --socket $R/run/service.sock --bundle $R/bundle --service-key $R/svc --keys $R/keys.json --person $PERSON)
```

| | Command | What to see |
|---|---|---|
| 22 | `$ASK --rating harmless` | `submitted: hand check of probe on mac.example, rated harmless`, then at once `approved: an automatic approval, verified with ssh-keygen`. No window, no prompt: the holder of the keys that do not ask signed |
| 23 | `$ASK --rating internal --param first=touch`, look, then touch | **the first approval with a touch.** A window named `pledge` comes up with the title `an agent asks for this to be carried out` and the lines `person` (`tester`), `agent`, `service` (`probe on mac.example`), `action` (`hand check`), `parameter` (`first=touch`), `the agent's claim`, `exposure` (`internal`), `damage`, `disruption`, `deadline`, and its one button, `Decline`. With it the system's prompt says `pledge (approval): approve hand check of probe on mac.example`. After the touch both are gone and the tool says `approved: a confirmed approval, verified with ssh-keygen`. **To see:** which of the two is in front, whether the prompt covers the window's lines, and whether the prompt came before the window was up (it must not: write down what was seen) |
| 24 | `$ASK --rating internal`, then **Use Password** and the login password | `approved: a confirmed approval`: user presence is Touch ID or the password |
| 25 | `$ASK --rating internal`, then press `Decline` in the window | the prompt goes away with the window; `declined` |
| 26 | `$ASK --rating internal`, then **Cancel** at the prompt | the window goes away with the prompt; `declined` |
| 27 | `$ASK --rating internal --deadline 20`, touch nothing | after 20 seconds the window and the prompt go away by themselves; `expired` |
| 28 | `$ASK --rating internal --deadline 60`, and with the window and the prompt up, in a third terminal `pkill -f pledge-first-approval/pledge-dialog`; touch nothing | the window is gone, and the prompt goes away at once without a touch; the tool says `refused: unavailable`; the first terminal says `pledge: the dialog program ended without an answer`. **Stop** if the prompt stays: a touch could then approve what no window shows |
| 29 | **to see:** `sleep 5; $ASK --rating internal --deadline 60`, lock the screen at once (Control-Command-Q), unlock after 15 seconds, touch | what the rules intend: nothing is refused for a locked screen, the prompt is asked again at the latest 5 seconds after the unlock, and the touch gives `approved`. Write down what the tool says, and whether the window was up behind the lock |
| 30 | `$P history --verify --state-dir $R/state --socket-dir $R/run` | three `key-created`, the delegation, then for each step from 22 on a line `request` with `approved`, `declined`, `expired` or `refused (unavailable)`, and before each that was asked a line `received`. The approved ones of mode `ask` name `key=confirmed`, the one of step 22 `key=automatic`; the line of step 28 has `why=the request's dialog could not be shown or broke: nothing is approved without it`. No line `the record breaks` |

## Undo

| | Command | What to see |
|---|---|---|
| 31 | `$P keys list --state-dir $R/state --socket-dir $R/run`; then for each of the three fingerprints `$P keys retire SHA256:... --state-dir $R/state --socket-dir $R/run`, touch | one prompt for each: `pledge (delegation): retire the key SHA256:... (it is deleted)`, `pledge (approval): retire the key ...` and, for the automatic key, `pledge (confirm): retire the key ...`. No output |
| 32 | `$P keys list --state-dir $R/state --socket-dir $R/run` | nothing |
| 33 | first terminal: Control-C; then `pgrep -fl pledge-key-holder` | `pledge serve` ends; the second command prints nothing: no holder is left |
| 34 | `security find-generic-password -s pledge-key-holder.key`, and the same with `pledge-key-holder.handle`, `pledge-key-holder.ended` and `pledge-key-holder.secret` | four times `The specified item could not be found in the keychain.`: the holder's secret went with its last key. For what is still found: steps 42 and 43 of [`holder-for-a-mac.md`](holder-for-a-mac.md) |
| 35 | `sudo rm -r $LIB; sudo rmdir /usr/local/libexec` | the copies are gone; the second command says `Directory not empty` if something else lives there, and leaves it |
| 36 | `rm -r $R; rm $P $A; make -C crates/p-ledge/mac clean` | the run's directory, the signed pledge and the Swift builds are gone |

Not in this run: `pledge setup` from a site bundle through the key holders
(it asks its question in the first terminal and then raises one prompt,
`pledge (confirm): set up pledge for ...`), a login with a shared key on the
SSH agent socket, the broker, a deadline that passes while the Mac sleeps,
and the release's package and identifiers.
