# One site per macOS account: moving a site to a second account on a Mac

*Runbook.*

For a person who is a person at two sites and has one Mac. `pledge` serves one
site per account: the state directory, `config.json`, `own-keys.json`, the
record, the sockets, the keychain group and the launchd service all belong to
the account ([`../SPEC.md`](../SPEC.md), section 7;
[`../../../doc/a-persons-approval-keys.md`](../../../doc/a-persons-approval-keys.md),
"One account, one site"). So a second site needs a second account. This page is
the form: the daily account (account A, an administrator) goes on to serve the
second site, and a new standard account (account B) serves the first. Every
Mac step is one subcommand of
[`../mac/person/site-account.sh`](../mac/person/site-account.sh); the site's own
steps (the invitation and bundle, the enrolment, the converge, the bound key's
line) are the site's hand script, which reads the enrolment file from the
hand-back directory named below. This page names no site, login or domain:
account A, account B, site 1, site 2.

It is **built, not run**: nothing of the script has run on a Mac, and what a
Mac does that this repository does not record is marked *not verified*. The
last section lists it.

## The cost, in one line

After the move, all work for site 1 is done in account B, the agents included;
account A's files are backed up only through site 2.

What a person uses pledge for at a site, and what account A still gets when the
site's pledge lives in account B:

| Use | Serves work done in account A? |
|---|---|
| approving requests of agents and services | only as approvals: a request from anywhere at site 1 reaches B's pledge, and answering one that needs the person means switching to B |
| agents (`pledge agents start`, delegations, pact talking to pledge's socket) | **no**. The agent and pact run in B: pledge's sockets lie in B's own 0700 directory |
| the SSH agent and the shared key for the person's own logins | **no**. A terminal in A reaches site 1's hosts through pledge only by A's own socket, which serves site 2 after the move. `ssh` to site 1's hosts is done from a terminal in B |
| the VPN certificate and profile | the profile is B's (user scope, its identity in B's login keychain; its key a file in B's state). Whether a tunnel B connected carries A's traffic, and whether macOS keeps it up while B is switched out, is macOS's and not verified |
| preserve's backup through the bound key | **no**. The bound key is served over the Mach services of B's own launchd domain to B's preserve only: B's preserve backs up B's home. A's files reach a backup through A's own pledge and preserve, at site 2 |
| pledge's app in the menu bar, the record, `pledge status` | each account sees only its own |
| programs the person admitted | an admission in B counts for B's programs only |

**Approvals with account B in the background.** B's serve is a launch agent of
B's session and keeps its link to the broker while B is switched out.

- Automatic approvals are signed without the person, also behind a locked screen
  (`../adr/mac-keys-after-first-unlock.md`).
- A request that needs the person is asked in B's session: pledge starts the
  dialog program as its own child, and the holder's prompt is B's. Nothing
  tells the person in account A: no program of this repository posts a
  notification. They must switch to B, type B's password (B's screen is locked
  when it is switched out) and answer there.
- A request nobody answers is expired at its deadline; the requester gets
  `expired` through the broker.
- While B is logged out there is no pledge for site 1 (the serve runs only in an
  Aqua session). The broker keeps up to five requests per agent until their
  deadline and delivers them at B's next sign-in if that comes first. After a
  restart B's keys are usable only after B's first login.

## The order

"In front" means that account's graphical session is the one on the screen.
Account A stays logged in through every step up to the end of step 9: logging A
out, or a restart, ends the serve of the release before, and site 1's approvals
stop until B signs in.

| # | Account in front | What happens | Command | Good end |
|---|---|---|---|---|
| 1 | A | read only: what runs and what this Mac's modes are | `check --other B` | one line a serve, the state, account B, the modes; `check: next: ...` |
| 2 | A | the package's serve leaves A's launchd, so that a crash of the serve you run by hand cannot hand the state to it | `hold-launchd` | `hold-launchd: the package's pledge serve is out of this session` |
| 3 | A | the site makes a new invitation for the same person and writes the bundle (the site's script); the one-time code comes by its other channel | the site's | the bundle in `~/Downloads`, its expiry, the code on paper |
| 4 | A | account B is made: System Settings, Users & Groups, Add User, **Standard**, the short name equal to the person's login at site 1 | by hand | `check --other B` finds it standard |
| 5 | B (fast user switching; A stays logged in) | first login of B: launchd loads the package's four agents, B's serve starts on an empty state; then `chmod 700 "$HOME"`; Touch ID fingers for B if wanted | by hand | `check` says home 700 and a session |
| 6 | A | the bundle and this script go to B | `hand-over --to B BUNDLE` | the sha256 of both, and the one command for B |
| 7 | B | a first setup in B: the bundle's sha256 is compared with A's screen; the one-time code is typed **in B's Terminal** at pledge's own prompt; pledge's window and the holder's prompt come in B | the command `hand-over` printed | `setup: set up for <person> at the site <site>`; the five fingerprints on B's screen; `hand-back: ...` |
| 8 | A | the enrolment: the site's script, `person enrol --in-person`, with the fingerprints compared against **B's screen** (or paper written at it); the person file committed | the site's | enrol accepts |
| 9 | A | **the converge of site 1's broker**, and the bound key's line where there is a backup | the site's | the broker runs with the new row. **This cannot be undone: see below** |
| 10 | B | B's pledge signs in (a refused sign-in is tried again at the latest every 60 s) | `confirm` | `confirm: connected to the broker of <site> as <person>` |
| 11 | A | the serve of the release before is ended (Control-C in its window), then A's whole state directory is moved aside and the package's serve starts on an empty state | `retire-old --other B` | `retire-old: ... account A's pledge serve runs on an empty state` |
| 12 | A, days later | when site 2 can enrol: the ordinary setup of [`setup-on-a-mac.md`](setup-on-a-mac.md) from site 2's bundle, then enrolment and converge at site 2 | not this script | as step 7, for site 2 |

Steps 4 to 10 are best done in one sitting. Until step 9, the serve of the
release before is the only thing serving site 1, so a logout, a restart or a
crash of it before then ends site 1's approvals until step 10. The approvals
rest between the converge of step 9 and B's sign-in in step 10: the converge's
own length plus at most about 60 seconds.

Each subcommand says, at its end, what to do next and in which account to type
it. It never asks for a command to be assembled by the person.

### The one step that cannot be undone

Up to step 8 everything is undone on the Mac (delete B, retire B's keys with
`pledge keys retire`) or in the site's repository (revert the commit). With the
converge of step 9 the person's row at site 1 holds B's approval keys in place
of the earlier ones. What is lost for good:

- the earlier confirmed, automatic, delegation and connection keys as the
  person's keys at site 1: the old serve's sign-in and its approvals are
  refused from that converge on;
- every delegation the earlier delegation key made for an agent: it chains to a
  key the row no longer holds (that this stops it at the services follows from
  what the row is; fundament's verification was not read);
- the way back: a release's pledge never reads the earlier key files, and an
  enrolment names only keys a setup made. Going back to account A for site 1
  would be a new invitation, a setup and an enrolment in A, which in turn
  replaces B's keys.

Not lost: the earlier files on disk, the record, anything at site 2, and any
line where the person put the public part of an earlier key by hand (it stays
valid where it lies until they remove it).

### What the script moves, and what it asks of the person

- `retire-old` moves A's **whole** state directory to
  `~/Library/Application Support/pledge.retired-<date>`, never only
  `config.json`: a setup merges the members of a `config.json` it finds, and an
  absent directory meets every requirement of a first setup for site 2 (no
  `config.json` of another person, site, broker or anchor; no `own-keys.json`
  with keys; no `vpn/key.pk8`). The moved directory holds the private keys of
  the release before **as files**. Deleting it is the person's own later step
  and cannot be undone; keep it until any line of such a key put somewhere by
  hand is removed.
- Between steps 11 and 12 A's package serve, if it were started on the earlier
  state, would read `config.json` as it stands and sign nothing (no key counts
  as its own without `own-keys.json`), start without the link to the broker,
  and refuse a setup from site 2's bundle while `config.json` names site 1. That
  is not harmful and no one sees it; the move is for the setup's sake.
- The script never reads, echoes or logs the one-time code. `pledge setup`
  asks for it on the terminal; the log has no prompt.
- The hand-over directory `/Users/Shared/pledge-hand-over-B` belongs to A
  (0755, the sticky bit of `/Users/Shared` keeps B from changing it); the
  hand-back directory `/Users/Shared/pledge-hand-back-B` belongs to B. Each is
  writable by its owner only, so no third account can put a file there.

## What a swap is caught by

- **The bundle**: pledge in B checks its tag under the one-time code before it
  reads it, so a bundle swapped by anyone who does not hold the code is refused.
  The sha256 that A's and B's screens show adds a check against a swap by
  someone who does hold the code.
- **The enrolment file**: it carries the tag under the code and the connection
  key's signature, and with `--in-person` the administrator compares the
  fingerprints enrol prints with the person's screen. That comparison against
  **B's own screen** is what binds the request to B's pledge: a file made
  elsewhere with the code shows other fingerprints. So the comparison is read
  from B's screen, or from paper written there, never from a log or from the
  hand-back directory. The script prints the fingerprints on B's screen only
  and keeps them out of its log, for that reason.
- **Not covered**: root, so account A through `sudo`; a swap by someone who
  holds both the code and the bundle; no attestation that the keys are in the
  Secure Enclave. The sha256 of the script finds a damaged or another copy, not a
  copy someone with write access made (it would not check).

## The hand session later in account A

The hand session (`ci/hand-test/session.sh`) refuses while any `pledge serve`
runs on the Mac, and `pgrep -f` without `-u` sees the processes of every
account. It also acts on the console account only when it uninstalls and
installs the package, and the uninstall ends only that account's agents. So the
other account is logged out first:

- `pause-other B` in A checks that B has no session and that no pledge serve
  runs on this Mac, and otherwise says the one instruction: switch to B, Apple
  menu, Log Out, come back, type it again.
- There is no resume: B's next login is it. After the session's last line, B logs
  in, launchd loads the reinstalled agents and B's serve starts on B's state with
  B's keys.
- The cost is that site 1's approvals rest for the length of the session.
- B is logged out before **every** uninstall or install, not only the session's:
  an uninstall ends only the agents of the account in front, so B's serve and
  holder would go on running from deleted programs and mix versions after a
  reinstall. The package's `preinstall` and `uninstall.sh` therefore refuse, before
  they change anything, while B has a session with one of the package's agents loaded or
  one of its programs running, name B and say to log it out
  ([`package-on-a-mac.md`](package-on-a-mac.md), "The refusal where another account is logged in"; not verified on a Mac). That the package ends B's
  agents itself is not built.

## Account B

- **Standard**, not an administrator: it then cannot change `/usr/local` or
  another account's files. `check` and `setup` refuse an administrator.
- **Home 0700.** A new account's home is not 0700 by default on every macOS
  version (not verified). `check` reads the mode; the line to fix it is
  `chmod 700 "$HOME"` in B.
- **A graphical login.** The serve, the holder's two services and preserve's
  serve load only into an Aqua session. An account that never logs in graphically
  gets no serve, not over `ssh`, not at boot.
- **FileVault**: where it is on, B should be an account that can unlock the disk,
  or site 1 is served after a restart only once A has unlocked it and B has logged
  in. `check` asks once whether it may run `sudo fdesetup list`, prints names
  only and drops sudo's timestamp (`sudo -k`).
- **Touch ID** is enrolled per account: B has no finger until the person adds one
  in B's System Settings. The prompt is `deviceOwnerAuthentication` on a key with
  user presence, so a finger or B's login password does it. Whether the same
  finger can be enrolled in two accounts was not verified.
- Two serves of two accounts do not conflict: the state directory and the record's
  lock are per account, sockets lie in `$TMPDIR/pledge` (per user on macOS, not
  verified) or `/tmp/pledge-<uid>`, the Mach services are names in each account's
  own domain, the keys are in each account's keychain, and the holder refuses a
  connection of another user. They share what is the Mac's: the programs under
  `/usr/local` and `/Applications`, preserve's snapshot helper (a system daemon
  for every account; how two backups at once through it behave was not read) and
  Full Disk Access of preserve, which macOS may keep per Mac and not per account
  (not verified: the person may have to give it again after each uninstall, and
  once for B).

## The security reading

**What is protected**: B's keys for site 1 (confirmed and delegation ask for
presence; automatic and connection do not), B's state (config, `own-keys.json`,
the record, `vpn/key.pk8` as a file), B's bound key and what preserve backs up of
B.

**Account A against B: organisational only.** A is an administrator, so through
`sudo` it is root.

- Root reads and writes every file of B's state, including `vpn/key.pk8`, a
  private key as a file.
- Root replaces the programs under `/usr/local` that B's launch agents start. The
  holder answers only a pledge signed by the team and the keys' access group is the
  team's; **on a Mac where account A holds the team's Developer ID identity in its
  keychain, A can sign a pledge or a holder that reaches B's keys.** It can then
  use B's automatic and connection keys whenever B is logged in, with no prompt.
  Keys that ask still need a touch or B's password in B's session, but a program of
  A's making chooses the words the prompt shows.
- It can load launch agents into B and read what B types.

**Programs of account A without root** (agents, pact, a compromised tool of A
that has no `sudo`): here the separation is real. They cannot reach B's sockets
(B's directory is 0700 and pledge checks its owner), B's Mach services (another
domain; the holder refuses another user), B's keychain items or B's files where
B's home is 0700. It is real only as long as such a program gets no `sudo`: a
timestamp left in a terminal of A, or a NOPASSWD rule, is root.

**Account B against A**: B is standard, with no `sudo`. It reads of A only what
A's modes let anyone read (where A's home is not 0700, B can read
`~/procession-archives` and the checkout); it cannot reach A's sockets, Mach
services or keychain.

**What a careful administrator wants to know before making the account** (`check`
reads these and says STOP on a deviation, so that none is a surprise):

- `/usr/local`, `/usr/local/bin`, `/usr/local/libexec`,
  `/usr/local/libexec/pledge` and the pledge program are owned by root and not
  writable by group or other. A `/usr/local/bin` that A owns (an older tool, an
  archive put there by hand) lets A replace the programs B's agents run **without
  `sudo` at all**.
- Both homes are 0700.
- B's password is its own, not A's and not stored in A: B's keys are unlocked by
  B's login, and a shared password makes B's keychain A's to open.
- The team's identity stays in A only. Never import it into B: it would give a
  program of B's the same reach into A's keys.
- No passwordless or cached `sudo` for agents that run in A.
- Fast user switching leaves B's session running with its screen locked, and B's
  automatic approvals go on. A thief of the unlocked Mac gets both sites' automatic
  keys until each site's administrator blocks them; the block is per site, so both
  administrators must be told.
- FileVault: which accounts can unlock the disk (above).

## What was never observed on a Mac

Nothing of the script has run on a Mac. Beyond that:

- what the key holder does in a session that is **not in front**: whether
  LocalAuthentication answers as behind a locked screen (then the request waits and
  pledge asks again at the latest every 5 seconds, so within about 5 seconds after
  the switch to B, until its deadline) or with any other pair (then the request is
  refused `presence-failed` at once). No read-only command shows it: one request
  needing a touch to B's pledge while A is in front, then the holder's unified log,
  is about 5 minutes of a hand step, for the release candidate's session
  ([`holder-protocol.md`](holder-protocol.md), "Not observed");
- that a window of another session does not show on A's screen;
- that a new account's home is 0700 or not, and that `$TMPDIR` is per user;
- whether a finger can be enrolled in two accounts, and what the holder asks where
  no finger is enrolled;
- Full Disk Access of preserve: once per Mac or per account, and whether the
  uninstall's reset takes it from both;
- how two backups at once through preserve's one snapshot helper behave;
- whether a root `launchctl bootstrap` into another account's domain loads agents
  as they should (this page does not use it: B is logged out instead);
- whether a tunnel B connected carries A's traffic, and whether macOS keeps it up
  while B is switched out;
- fundament's handling of a delegation whose key has left the row;
- the forms of the script's own commands, each read from the program's own source or
  from a hand page of this repository where one records it, otherwise not run:
  `dsmemberutil`/`id -Gn` for the administrator test (`id -Gn` is used),
  `fdesetup status` and `fdesetup list`, `stat -f` and `ps -axo` field widths,
  `launchctl print` output lines (`state =`, `pid =`, `Could not find service`), and
  the terminal column of `ps` as the mark of a serve by hand.
