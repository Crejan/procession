# p-ledge - specification

Holds a person's keys on their own machine and decides what they are used
for. Two jobs: an SSH agent with a rule per program, and the person's end of
the approval system, in which services ask before they act. Binary `pledge`.

It starts from the SSH half of Atticus (the Secure Enclave key, the
in-process SSH agent, its signing rules), taken out of the backup program.
The backup half is p-reserve, which becomes one of this program's clients.
Atticus stays as it is.

License: MIT OR Apache-2.0.

Status: built with keys in files, which protect nothing against the user
who runs pledge. `pledge serve` runs the SSH agent socket, the key holder
process, the control socket, the dialogs on a terminal and the record, with
the order of the four rules of section 3 in `src/policy.rs`. Approvals on
`service.sock` (section 4) and the delegations of `pledge agents start`,
`list` and `withdraw` are built, and so is the connection to the broker over
TLS (stage 2). `pledge setup` from a site bundle, `pledge status` and
`pledge --version` with release and commit are built (section 7), and so are
the service entries (`doc/approval-formats.md`, section 13): verified, kept,
and used for the services of an agent and for hosts' keys, and the notice when
the site pins another release (section 4). The key holder for a Mac, with
Secure Enclave keys and the presence check in hardware, is built
([`doc/holder-for-a-mac.md`](doc/holder-for-a-mac.md)), and so is the dialog
program that shows a request ([`doc/dialog-for-a-mac.md`](doc/dialog-for-a-mac.md)).
`pledge serve` starts them, or reaches the holder's service, where
`config.json` names them (section 8, "What `config.json` chooses"); without
that it runs as before, with keys in files.
Together they are checked only against the holder's fake and the dialog
without a window: no approval has gone through pledge with a signed holder
and a touch ([`doc/first-approval-on-a-mac.md`](doc/first-approval-on-a-mac.md)
is the hand check for it, and [`doc/setup-on-a-mac.md`](doc/setup-on-a-mac.md)
the one for a person's setup from a site bundle with the installed package's
holder: both are built, neither has been run). Who a program is from its code
signature is built (section 3, "As built") and checked against a model of the
Mac's answers only; `mac/hand-test/identity-run.sh` is the hand check for it, not
run yet. Not built: a native dialog for the questions that have a yes among their
answers. Of a site bundle's VPN, the VPN key with keys in files, its signing
request in the enrolment request, the command that takes the VPN certificate
(`pledge vpn take FILE`) and, on a Mac, the profile it writes are built, and so is what ends the VPN key
(sections 2 and 7), under every form of keys, and the renewal of the VPN
certificate with the profile written again and `pledge vpn profile` (section 7).
The profile and the renewal have been checked on no Mac (section 7); the hand checks M1 to M8 of the
ADR `vpn-profiles-on-a-mac` are [`doc/vpn-on-a-mac.md`](doc/vpn-on-a-mac.md) and its script, built and not
run. The name is a working name.

The approval system as a whole is [`doc/approvals.md`](../../doc/approvals.md).
This document uses its terms (its section 1) and specifies only what pledge
does. In particular: "agent" alone is an AI agent; the SSH agent is always
written out. A "request" is a service's; what arrives on the SSH agent
socket is a "signing request".

## 1. Functions

| # | Function |
|---|---|
| F1 | Manage keys: create, print the public parts, retire |
| F2 | Offer keys to local programs over the SSH agent socket |
| F3 | Admit or block local programs |
| F4 | Answer requests for approval: refuse, sign at once, or ask the person |
| F5 | Issue a delegation for an agent; withdraw one |
| F6 | Keep the record |
| F7 | Be set up from a site bundle; say how it stands (section 7) |
| F8 | Know the site's services from their own signed entries (section 4) |

## 2. Keys

One key per purpose. A key is used for its purpose and nothing else.

| Key | Purpose | On the SSH agent socket | Presence check |
|---|---|---|---|
| bound | one program's login to one server (p-reserve's to its repository) | for that program and that login only | none |
| shared | logins and signatures of every other local program | yes | each signature |
| confirmed approval | approvals the person was asked for | never | each signature |
| automatic approval | approvals in mode `automatic` | never | none |
| delegation | an agent's certificate | never on `agent.sock`; for issuing, pledge hands it to its own `ssh-keygen` child over a private socket | each signature |
| connection | pledge's sign-in to the broker | never | none |

**The VPN key.** Beside these, a person whose site has a VPN has the key of
their VPN certificate (`doc/approval-formats.md`, sections 12 and 14). With
keys in files it is the one key pledge makes in its own process, not through
the key holder, under every form of keys, also where `config.json` names a key
holder: ECDSA P-256, kept as PKCS#8 in `vpn/key.pk8` in the state
directory (0600 in a directory of mode 0700, written atomically and synced).
The key holder is never asked to make, keep or hand out it.
It signs its own signing request and nothing else; the renewal, which is not
built, will be its second use. On a Mac its bytes go into the PKCS#12 of the
VPN profile (section 7), which is the only other place they are read for. Beside
it pledge keeps files of the VPN (the last paragraph of section 7). It is no purpose of `pledge keys`, is not in
`own-keys.json`, is offered on no socket, and is never printed or copied. Its
point is none of the four approval keys'. pledge makes it at a setup from a
bundle with `vpn` where it holds none, and never over a file that is there (a
first setup takes none that is there: see below). A
`vpn/key.pk8` that is a symlink or no file, has another mode than 0600 or
another owner, is no P-256 key in PKCS#8 or holds one of the four approval
keys, or whose directory is not the person's alone, refuses a setup again
(`bad-vpn-key`), and the terminal of `pledge serve` names it. A key holder
changes none of this (ADR `vpn-profiles-on-a-mac`, "Where the VPN key lies").

**What ends a VPN key.** An expiry ends none: a renewal keeps the key, and
after a full expiry a setup again sends its request over the key pledge holds.
A setup again keeps it. Retiring one of the four keys does not retire it. A
first setup, where none of the four purposes has a key, is refused
(`already-exists`) where a `vpn/key.pk8` is there, whether or not the bundle has
`vpn` and whatever the file is, before the question; the words name the VPN key
and `pledge keys retire vpn`. Why: a first setup can be for another person or
site, and a key kept across it would carry one person's VPN identity into
another's request; and pledge deletes no key by itself.

`pledge keys retire vpn` (the command `vpn.retire` of `control.sock`, which takes
no arguments) retires it, while `pledge serve` runs: after one presence check
that names the site and says that the VPN key is deleted, and under the lock
that every key is made and retired under, it deletes the certificate pledge
keeps for it and its start (`vpn/certificate.json`), a profile file and what
status says of it (`vpn/profile.json`), the copy of the site's TLS root that
`security` read (`vpn/tls-root.pem`, there also where the trust was not
given), and last
`vpn/key.pk8`, so that a failure in between leaves a key that can be retired
again; then it records `vpn-key-retired` (section 6) and says, on the command's
terminal, that the profile `<site> VPN` is to be removed in System Settings on a
Mac, and to tell an administrator, since the certificate stays good at the
gateway until it expires or the site revokes it. `vpn/site.json`, the bundle's
`vpn` that the key's certificates are checked against, is deleted with the key
(after the certificate and the profile file, before the key), so that a site
that replaces its VPN CA reaches a person through this command and a setup
again. The IPsec trust in the site's TLS root, where it was given, stays.
Where none is there: `not-found`, and no question. It is
refused (`presence-denied`) without the person's yes, and nothing is deleted.
`pledge keys list` and `keys.list` show the VPN key beside the keys, not among
them: the member `vpn` of the answer, and one line `vpn` with whether a
certificate for the key is held and until when (`no certificate`; or that the
key cannot be used, and why).

Every SSHSIG namespace ending in `@procession` is reserved for the approval
system (`doc/approval-formats.md`, section 1). The SSH agent socket refuses
a signature in any of them, whichever key is named. The connection key signs
in the namespace `connection-v1@procession`.

- Keys are made in the machine's key hardware and never leave it. On a Mac:
  [`doc/keys-on-a-mac.md`](doc/keys-on-a-mac.md), where the keys are and what
  protects them.
- **How a key becomes known elsewhere.** `pledge setup` makes the four lower
  keys at once and puts their public parts into the enrolment request, which
  goes to an administrator (section 7). Made one by one with `pledge keys
  create`, they go as one block, as `pledge keys list` prints them. Either way
  the administrator enters them in the site project; nothing else makes them
  valid. What the administrator takes is as safe as the person's account at
  the moment of the setup or the hand-over (section 7, "Who answers on
  `control.sock`"). There is one key per purpose, whichever way it is made. A
  pledge that
  is set up answers a later bundle of its site, after an expiry, with the four
  keys it has (section 7, "Setting pledge up again"). A bound or shared
  key's public part goes wherever the person wants to log in with it, as
  with any SSH key. One bound key is the exception: preserve's for the
  site's backup, which a setup makes and which reaches the site in the
  enrolment request and by no other way (section 7).
- **Which keys are pledge's.** pledge writes down every key it makes when it
  makes it: the public half its key holder's `create` returned, with the
  purpose and the protection, in `own-keys.json` in the state directory
  (atomic, synced, 0600; refused whole if it does not read, and pledge then
  does not start). Only such a key is offered, used, or named to a site, and
  only with that purpose and protection. A key a holder lists that pledge did
  not write down is not pledge's: `pledge keys list` shows it as `not-own`,
  `pledge keys retire` deletes it, and nothing else touches it. An enrolment
  request names exactly the keys `create` returned in that setup; a later one
  takes them from the file, never from what a holder lists. This is what
  stands against a key another program put where the holder keeps its own
  ([`doc/keys-on-a-mac.md`](doc/keys-on-a-mac.md), attack 15). The file is the
  person's, as `config.json` is: it does not stand against a program that
  writes pledge's own state.
- **A missing `own-keys.json` is never made from the record.** At a start
  without it no key the holder lists counts as pledge's, and nothing is
  written; pledge writes the file when it next makes a key. Where the holder
  lists keys, pledge says so on its terminal at each such start, with what to
  do: put the file back from a backup and start pledge again; without one,
  delete each `not-own` key (`pledge keys retire`), make new keys (`pledge
  setup` or `pledge keys create`), and have an administrator enter the new
  ones and block the old.
- **A state from the builds `release-2026-12-01` and
  `mac-unsigned-release-2026-12-01`, or older,** has no such file, so its keys
  do not count: they are withdrawn and new ones made, as above. Where its
  `config.json` names a broker, `pledge serve` starts without the link to it,
  here as after any loss of the file (section 7).
- **A key that ended** (the key holder no longer signs with it) is listed as
  `ended`, offered to nobody and never handed to a holder again: a request
  that needs it is refused `unavailable` before anyone is asked.
- **A bound key** is created for one program and one login (user and host
  key). The host is fixed by its host key's fingerprint, always; a name is
  for showing only, taken from `known_hosts` where pledge finds one. The
  program is fixed by its code signature at that moment.
- **Retiring** a key: pledge deletes its own copy and records that. That
  ends the key only if no copy exists. For the four lower keys the
  administrator's block is what ends a key; the person tells an
  administrator, because the site project still lists it. On a Mac:
  [`doc/keys-on-a-mac.md`](doc/keys-on-a-mac.md), section 3.5.
- **A lost or replaced machine**: its keys are gone with it. An administrator
  blocks them and enters the new machine's (`doc/approvals.md`, flow D). A
  new bound key is switched to only once it is installed on the server it
  logs in to; otherwise the program locks itself out.
- One machine per person.

SSH certificates for logins (a bound or shared key certified by a site's
user CA, as Atticus supports) are not in the first version.

## 3. Local programs

For a signing request on the SSH agent socket. The order is fixed and the
first match wins:

1. Data the SSH agent cannot interpret is **refused**, whichever program
   sent it. Only an SSH user authentication and an SSHSIG signature are
   interpreted.
2. A key is offered only for its purpose: a bound key to its program for
   its login, a shared key to every program that has no bound key. A signing
   request for any other key is refused without a dialog.
3. A bound key signs without a dialog. On macOS a release's pledge offers a
   bound key whose program is a `signed:` name of pledge's own team only over
   its XPC service `de.c-it-work.procession.pledge.bound`, never here: a
   request for it on this socket is refused without a dialog, with the
   reason in the record; a pledge that is not a release's keeps it here and
   says so at its start (ADR `preserves-bound-key-only-over-xpc` in
   `doc/adr/`). The backup target has a service of its own (section 7), which
   carries no signing request. *As built* (`src/bound_service.rs`, `src/agent_conn.rs`; tested
   on Linux against a model of libxpc, not shown on a Mac): the reason in the
   record is `only-over-bound-key-service`. The service's listener requires
   p-reserve's engine (Developer ID of pledge's team, the identifier
   `de.c-it-work.procession.preserve`, none of the three entitlements that let
   code in), so a bound key of another program of the team is offered nowhere.
   The requirement language has no term for the hardened runtime: pledge also
   reads the signature of the connection's process and judges it as the rule per
   command and peer does (section 7) before it serves a request. That is a
   reading of a process by its id, not of the message's sender: it refuses a
   sender without the hardened runtime only while that sender is still the
   process under the id, and an `exec` after sending passes it. p-reserve's
   hardened runtime is a property of how it is signed. **Known limit**, as for
   pledge towards its key holder: a copy the team's identity signs under
   p-reserve's identifier without the hardened runtime lets code in, and with it
   the bound key. One message is
   one SSH agent request with its length, and one reply the same; any other
   message, another user's connection and a process that fails that judgement
   end the connection with a line on the standard error. `launchd` gives the
   service to the launch agent's `pledge serve` only: one started otherwise says
   so and runs on, and offers those keys on neither way.
4. For a shared key:
   - a **blocked** program is refused without a dialog;
   - an **unknown** program is put to the person;
   - an **admitted** program gets a presence check for each signature.

An answer "block" is recorded as a decline of that signing request, because
the person said no to it, and the block itself as an event; later signing
requests of that program are refused, reason blocked; so is one that waits at its
presence check when the block is set, which is looked at again after the check.

What the person can answer about an unknown program:

| Answer | Effect |
|---|---|
| block | refused from now on, without a dialog |
| decline once (the default) | this signing request is refused; the next one asks again |
| admit once | this signing request goes on to its presence check; the next one asks again |
| admit generally | the program may ask from now on; each signature still gets a presence check |

No answer makes a shared key sign without the person. On the terminal,
admitting generally asks for the program's name to be typed, not for a
click. In pledge's window it is a click, which a program can send as well as
a person, so it lasts only after a presence check of the key holder's that
names the program (section 5).

**Who a program is.** On macOS the code signing identity (team and
identifier; for ad-hoc signed code its hash and path) of a link in the
connecting process's chain that the person picks. Never the command line,
never the path alone. The chain has holes: `exec` and re-parenting drop
links, and a program with its own SSH implementation ends the chain at
itself. With an incomplete chain only the two "once" answers are offered.
"Admit generally" is offered only for code signed with a Developer ID and the
hardened runtime, and for an ad-hoc signed build by its hash, which lasts
until the binary changes; Apple's own tools count only as a lower link of a
chain whose upper link qualifies. Every other program gets only the two
"once" answers (ADR `admit-generally-only-identified-code`).

*As built* (`src/code_identity.rs`; on a Mac `src/code_signature_mac.rs` reads
Security.framework and `libproc`; elsewhere a program is still its path and every
answer is open). Read of each process of the chain: what it is signed with
(Developer ID of a team, Apple, ad-hoc, another certificate, none), the identifier,
the hash of the code directory, the hardened runtime, whether the system holds the
running code valid, a debugger, and the entitlements `get-task-allow`,
`disable-library-validation` and `allow-dyld-environment-variables`.

- **The name** decisions are keyed to, and the `program` of the record and of a bound key:
  `signed:<team>:<identifier>` for Developer ID code, `apple:<identifier>` for Apple's,
  `adhoc:<hash>:<path>` for ad-hoc code, and the path for what is signed by none that
  counts. A moved or updated Developer ID program keeps its name; a changed ad-hoc binary
  does not.
- **Which link names the program**, until the person can pick one in a window: the
  connecting process, unless it is Apple's own, then the nearest link above that is not.
  A chain of Apple's own alone names the connecting tool.
- **"Admit generally" is possible** only if that link is Developer ID code with the
  hardened runtime, valid, not debugged and without those three entitlements, or an
  ad-hoc build with its hash, and the walk by parents from the connecting process ends
  at `launchd` unbroken: no parent that cannot be read, no loop, at most 32 links, and
  no link that cannot be read below the one that names the program. Links above it need not be
  readable (`login` runs as root). A process whose parent ended is a child of `launchd`
  and is not told from one started there.
- **What the person answers** is enforced by the SSH agent socket, not by the dialog: an
  "admit generally" about a program that does not qualify is taken as "admit once", the
  person is told why, and nothing is kept. The terminal still offers all four answers;
  the window offers "admit generally" only where it is possible and a key holder asks.
- **When it is read:** once, when the connection is accepted, for the whole connection.
  A process that `exec`s after it connected, or a connection another process holds the
  descriptor of, is named as the program that connected. This is the hole the ADR
  `mac-holder-answers-only-an-allowed-caller` describes; it is not closed here.
- **A bound key** is made over `control.sock` only for a name that a signature gives
  (`signed:` or `adhoc:`) where this pledge is a release's (section 7, "The rule per command
  and peer"); elsewhere the program is its path, as given.
- **Not built:** the person's pick of another link.

**Service URLs.** A service URL in `config.json` (or `--service`, or an `agents.start` argument) must keep the rules of the hand-over
(`p_act::pact::bundle::check_url`): `https` naming a DNS name, never an IP literal, or plain `http` only to a loopback IP literal
(a strict `127.x.y.z` or `[::1]`; `http://localhost` is refused). A configuration that breaks it is refused at load, naming the
entry and the rule and never the URL; `agents start` checks again before it asks or issues anything, so the write error of `pact`'s
bundle writer is no longer reachable for a URL.

**Which `ssh-keygen`.** pledge starts only the system's, `/usr/bin/ssh-keygen` (root-owned, not writable by group or
others, nor its directories; OpenSSH 8.9 or later), with a cleared environment; the one variable added is the
private SSH agent socket when pledge issues an agent's certificate. `pledge serve` refuses to start, with the
reason, if it is not so. Changes behaviour: an OpenSSH earlier in `PATH` (Homebrew's) is no longer used. The
holder's own keys are made with `ring` and start no program.

**What a login must carry.**

- A user authentication is bound to the session (`session-bind@openssh.com`)
  and to a host key the SSH agent verified against `known_hosts` or a
  `@cert-authority` line. A revoked entry counts as unknown. A client that
  does not bind (older than OpenSSH 8.9) cannot use pledge's keys; there is
  no setting for it, and the dialog and the record say why. Unbound is
  refused.
- A forwarded SSH agent connection is refused.
- **A login must fit to be shown.** The user is at most 64 characters, the host name (the names listed for the
  host's key, as the dialog shows them) at most 170, user, `@` and host together at most 240. A login over a bound
  is refused without a prompt or dialog, reason `not-showable` in the record, and pledge tells the person why,
  with the advice to give the host a shorter alias in the ssh configuration (`ssh` itself only says the SSH
  agent refused). Nothing is shortened, and the fingerprint is never shown instead of a name for lack of room:
  that is a different rule, which stays (a host pledge cannot name is shown by its fingerprint). Changes
  behaviour: a login that was shown before can now be refused.
- A presence check covers one login. A shared connection (`ControlMaster`)
  carries later sessions that never reach the SSH agent; the setup
  instructions turn it off and the server limits sessions per connection.
  The SSH agent cannot read a client's effective options reliably, so this
  stays a rule for the setup, not a check.

**Which signatures a shared key gives.** SSHSIG in the namespaces `git` and
`file`; any other namespace is refused. The dialog names the namespace.

## 4. Approvals

What pledge does with a request, which arrives from the broker or, in stage
1, from a service on the same machine (section 7):

1. It checks the call inside the request: signed under a delegation pledge
   issued itself, not ended, not withdrawn; the grant pledge keeps for it is
   the one the call's certificate fixes ("The grant is fixed in the
   certificate", below); the host and service the call
   names are among those the delegation is for; its parameters are within
   what the delegation narrows them to ("Narrowings", below); the call's deadline has not
   passed and is not further away than the longest allowed; pledge has not
   decided on this call's identifier before (`doc/approvals.md`, R5: the
   same request again gets the same answer again, from a store on disk; a
   different request under a used identifier is refused).
2. It checks the request: signed by a service key that a host it knows
   certified ("Which key is a host's", below); that host and the service's
   name are the ones the call names. The request holds the call as the bytes the agent signed, so action,
   parameters and deadline cannot differ (`doc/approval-formats.md`).
3. It checks that it can show every field as it is: none too long, none with
   control characters, bidirectional marks or line or paragraph separators.
4. If any of these fails, the request is refused and recorded. No dialog.
5. It applies the limits on how much an agent may ask
   (`doc/approvals.md`, section 7). How many requests of one agent may wait
   is a setting of pledge, five by default.
6. It derives the mode from the request's rating and the delegation's two
   ceilings (`crates/p-act/src/rating.rs`):
   - `refuse`: it answers no;
   - `automatic`: it signs with the automatic approval key;
   - `ask`: it asks, in one step. pledge's dialog shows the request and
     the presence check is raised together with it; the person's answer to
     the presence check is the yes, and there is no approve button before
     it. Then it signs with the confirmed approval key. A decline in the
     dialog, or a cancel at the presence check, is the person's no. **No
     touch approves what pledge's dialog did not show**: the presence check
     is raised only once the dialog says that the request is on the screen,
     and it is stopped when the dialog ends, whatever it ends with. A dialog
     that cannot be shown, dies, keeps silent or says what its protocol does
     not know is a question that could not be asked: the request is refused
     `unavailable`, not stored, and not counted as a decline; a signature
     that arrives after the dialog ended is not used. In the
     development form (section 8: keys in files, questions on a terminal)
     no key enforces a presence check, so the dialog asks whether to
     approve and a second question stands in for the presence check.
7. It keeps the call's identifier as used until the call's end, from the
   moment it approved or the person declined, and records the request, the
   answer (approved, declined, refused, expired; or cancelled, when the
   service gave up first), the key and the agent. Without a record entry
   there is no approval.

A request rated at the top of any scale (`secret`, `lasting`, `outage`) is
never signed with the automatic approval key: pledge does not let an automatic ceiling be set that high and
does not honour one it finds.

A "no" at the presence check is a decline: it counts toward muting and uses
the call's identifier. A mute refuses new requests; those already waiting stay. When the same request is submitted on several
connections, there is one dialog, and it closes when the last submitter of
those bytes has gone. The same bytes submitted after that, or after the
broker's request was closed because the broker cannot clear (section 4), are
a new request with a dialog of its own, even before the old dialog has
closed; only a verdict the old request keeps answers them instead. A dialog
shows every field whole, up to the formats'
limit for it; the parameters of a call together are at most 2000 characters,
beyond that the request is refused as not showable. The identifier is marked
used before the approval is signed: a crash in between costs a second
decision on the same bytes, never a second signature in circulation. A
delegation that was started and whose bundle was not handed over was never a
delegation: the record has an event of its own for it
(`delegation-not-delivered`), and "withdrawn" there always means that
something which could sign was stopped.

An answer that cannot be written is still answered again until pledge exits; until the store is written again, new
requests are refused unavailable.

**Deadlines.** pledge refuses to sign after a request's deadline, closes a
dialog that is still open when it passes, and records the request as
expired. It watches the deadline itself.

**When the presence check cannot be made.** Where the key enforces the
presence check, a request that needs it while none can be made (the screen is
locked) is not refused: it waits like a queued request, pledge asks again when
the screen unlocks and at the latest every 5 seconds, and at its deadline it is
expired; the record says why it could not be asked. A cancel at the system's
prompt is the person's no. A finger not recognised raises dialog and prompt
once more; a second failure, or an ending pledge's table does not know, is
refused with `presence-failed` (ADR
`mac-presence-check-per-signature-also-for-a-plan`).

**Refusal reasons.** A refusal carries one code of this closed list, never
text; pledge puts nothing it received into what it sends. A reader maps a code
it does not know to `unknown`. Which of them are stored and given again, and
which are passing conditions, is `doc/approval-connections.md` section 3.7.

| `reason` | The check that failed |
|---|---|
| `malformed` | the request or the call in it is not valid (does not parse, a certificate that breaks the formats, a signature that does not verify) |
| `unknown-delegation` | a well-formed call not under a delegation this pledge answers for |
| `delegation-ended` | its delegation's validity has passed |
| `delegation-withdrawn` | its delegation was withdrawn |
| `service-not-delegated` | the call names a host and service its delegation was not issued for; an entry without services or without a salt, issued by an earlier pledge, is for none |
| `parameter-not-delegated` | a parameter is outside what the delegation narrows it to, or the service's entry no longer marks a name the delegation narrows |
| `deadline-past` | the call's deadline has passed |
| `deadline-too-far` | the deadline is more than 10 minutes ahead |
| `call-used` | pledge already decided on this call's identifier, for other bytes |
| `service-mismatch` | the request is not signed by a service key a host pledge knows certified, or host and service are not the ones the call names; also where `config.json` and the site's entry have different keys for the host |
| `not-showable` | a field is too long or holds a control character, a bidirectional mark or a line or paragraph separator |
| `limit` | too many requests of this agent are waiting |
| `muted` | the person declined this agent three times within ten minutes |
| `ceiling` | the rating is above the delegation's ask ceiling |
| `unavailable` | pledge could not ask, could not write the record, or its own stored data is unusable, a delegation's entry that its certificate does not fix among it |
| `blocked` | the person or the key is blocked at the broker (stage 2) |
| `presence-failed` | pledge asked and the presence check could not be completed; not a decline, and only where a key enforces the check |

**Delegations.** pledge writes neither a certificate nor a private key
itself: OpenSSH does. The agent's key pair is made by `ssh-keygen -t
ed25519` in a private temporary directory, read and removed. The
certificate is made by `ssh-keygen -s <delegation public key> -U`, which
gets its signature through a private SSH agent socket that pledge offers for
that one issuing (in a directory only the person can enter, holding only the
delegation key, closed when `ssh-keygen` exits). The reader sees the
certificate to be signed in that signing request, reads it with p-act, and
lets the key holder sign only if it is an agent's certificate by
`doc/approval-formats.md`, section 3.1, for this person, with the groups, the
validity and the digest of the grant the person just chose. The key holder still parses nothing.

A delegation exists only once the bundle with key and certificate has been
handed over (`agents.delivered` on `control.sock`): until then pledge signs
for no call under it and has not registered it, and a control connection
that closes first ends it, leaving a record entry. A bundle is never
written to a terminal. A bundle file is created exclusively and set to exactly 0600 whatever the umask; an
inherited ACL on macOS is not removed by chmod and is not checked. The key's bytes are held in a type that cannot be
printed or logged. Which services the bundle names is the person's own file
or options, or the entries pledge verified; never the broker's word.

**The services a delegation is for** (ADR
`doc/adr/a-delegation-is-for-the-services-it-was-issued-with.md`) are those
its bundle names: pledge keeps their hosts and names in its entry of the
delegation, beside the ceilings. A request whose call names any other
service is refused with `service-not-delegated`, whatever its rating, so
also where it would have been signed without asking. The check comes once
the call verifies under the delegation (step 1), before the request's
signature, the limits and the ceilings. The record entry has the service and
the host. The first such refusal under a delegation is told to the person
once (the entry keeps when): a holder that got its bundle from pledge never
asks for another service, so the delegation's key may be in other hands, and
`pledge agents withdraw` ends it. A delegation is not issued without a
service, nor with one named twice. This is pledge's own check: neither the
broker nor a service learns the services.

**The grant is fixed in the certificate** (ADR
`doc/adr/a-delegations-grant-is-fixed-in-its-certificate.md`, with its
principle: what pledge lets through is covered by a signature with the
person's key, and a file alone widens nothing). The grant is the two
ceilings, the services and the narrowings. At `agents start` pledge draws a salt of 32 random bytes,
keeps it in the delegation's entry, and puts the digest of salt and grant
into the certificate's extension `grant@procession`
(`doc/approval-formats.md`, section 3.1), which the delegation key signs. At
every request, once the call verifies under the delegation and before the
service is looked at, pledge computes the digest again from the stored entry
and compares it with the extension of the certificate in the call's
signature. The certificate counts only if a delegation key of pledge's signed
it, whichever key the entry names. A difference refuses the request
`unavailable`, which is not stored; the first one under a delegation is told
to the person (the entry keeps when) and recorded (`delegation-unusable`), and
`pledge agents list` marks the delegation. An entry without a salt was issued
by an earlier pledge and is for no service: its requests are refused
`service-not-delegated`, the person is told once to start the agent again,
and `pledge agents list` says so. What the digest does not cover stays the
file's: a withdrawal (held by the broker once it stored it, until then only
by the file), when the delegation last asked, the notes that the person was
told, and the entry's being there at all. With keys in files (section 8) a
program that reads the keys signs without pledge, and the digest protects
nothing against it.

**Narrowings** (ADR `doc/adr/city-mail-as-a-procession-service.md`,
proposed; the operator's Q6 b, Q7 1 and Q8 2 there). A delegation may narrow a
parameter of a service. At `agents start`,
`--narrow [name@host/]tool.position=value` gives one exact value, equal byte
for byte, and `--narrow-pattern [name@host/]tool.position=pattern` a pattern in
the `regex` crate's syntax that must match the whole value
(`p_act::pattern`), within the engine's standard limits and no others. Both
are repeatable; a value passes a position's narrowing if one of its exact
values or patterns holds it. `tool` is the action's words joined by `_`;
`name@host` is needed where the delegation is for more than one service.
Everything after the first `=` is the value.

- **Only a marked position** of a service named from its entry: a good entry
  pledge holds, and verified since it started ("The store", below), marks the
  position `narrowable` (`doc/approval-formats.md`, section 13). A service
  named by URL, by `--service host/name=url` or in `config.json`, takes no
  narrowing, and neither does one whose entry has not come since pledge started
  (`narrowing-not-offered`; `pledge serve` says which of these). Refused also,
  before anything is asked or issued: no service or another one named where one
  is needed (`narrowing-service`); a value with a control character, a
  bidirectional mark or a line or paragraph separator, which could not be shown
  as it is (`bad-arguments`; a pattern can still name such a character by an
  escape); a pattern that does not compile (`bad-pattern`; `pledge serve` says
  which and why); and narrowings so large that `agents list` could not show the
  delegation in one line of `control.sock`, about 80 KiB with its groups and
  services (`narrowings-too-large`).
- **Kept** in the delegation's entry by position name and form, and part of
  the grant: the certificate fixes them. The question at issuing and `agents
  list` show each on a line of its own by service, tool and position, an exact
  value as itself, a pattern as written with the words "the whole value
  matches" (`agents list --format json` escapes strings as every JSON output of
  pledge does). The bundle says nothing of them.
- **Checked** after the service binding and before the request's signature, the
  limits and the ceilings, whatever the rating. The name is resolved to a place
  by the good entry pledge holds for that host and service at the time of the
  request, and only if pledge verified it since it started: never by the places
  `services.json` stores. If the entry no longer marks any one of the names the delegation
  narrows for that service, every call of that service is refused, so a release
  that renames or moves a position or renames its action cannot widen a
  delegation. A call of a narrowed action without a value at a narrowed
  position, or with one that nothing holds, is refused. Both are
  `parameter-not-delegated`, a verdict. A position the delegation does not
  narrow is not narrowed. With no good entry of the service, or one that is
  only read from `services.json`, the name cannot be resolved: `unavailable`,
  not stored.
- **Recorded and told.** The record entry names the call's action and the
  narrowed action and position (`narrowed`), never the value or another
  parameter. The first `parameter-not-delegated` under a delegation is told to
  the person once (the entry keeps when). The agent was told nothing of the
  narrowing, so the words say that it may only have tried, may have been misled,
  or its key may be in other hands.

Issuing: the person picks groups, the two ceilings, the services and the
narrowings; a presence check, whose question lists all of them, the services
grouped by name (`probe on 3 hosts: a, b, c`), and for services from entries
also the host and port of each URL (`reached: player@h at h.example:8444`);
pledge creates the agent's key pair, issues its certificate
with the delegation key (the person as its only principal, the groups in
the extension `groups@procession`, the grant's digest in
`grant@procession`; `doc/approval-formats.md`, section 3.1),
registers it with the broker, and writes key and
certificate to where the person's start of the sandbox reads them (standard
output of `pledge agents start`, for a pipe into an SSH connection, or a
file only the person can read). pledge keeps the ceilings, the services,
the narrowings, the salt and the certificate, not the agent's private key. `pledge agents list` shows
the delegations pledge issued, the services each is for, its narrowings and
when each last asked; pledge cannot know
whether an agent still runs.

The person is the `person` member of `config.json`: the person's name in the
site project, which is the login of their Unix account on the site's hosts
(`doc/approval-formats.md`, section 2). It is not the name of the account
pledge runs in. pledge does not start with a `person` that is not such a
name.

Withdrawing: pledge stops signing for that delegation at once and tells the
broker. A request that waits under it is refused `delegation-withdrawn` and
its dialog closes. A request that came through the broker is refused by the
broker in the same step (`delegation`, also for a block of the delegation key),
and the service hears the first of the two refusals; pledge's record has its own
reason (`delegation-withdrawn`, `blocked`), or `cancelled` where the broker took
the request back first. Once a request has passed the first checks, a withdrawal, a
block or the delegation's end can still arrive: pledge looks again before it
asks, before it signs and as it records an approval, and a signature made
meanwhile is thrown away. An approval recorded before the withdrawal stands, and
so does a yes that a cancel, or the broker turning not-ready, crosses: the yes is
for exactly these bytes.
The broker's answer says whether it stored the withdrawal. pledge
writes that into the record with the withdrawal; while it is in force but
not stored, pledge sends it again at every sign-in and at most once a minute
on a standing connection, until the broker says stored. The person is asked
nothing; `pledge agents list` and `pledge history` show it as a state of the
withdrawal, not as an alarm. A registration the broker answers with
`not-registered`, `unavailable` means the agent is not started: the
delegation is not delivered, the person is told that the broker could not
take it and that they can try again, and pledge does not try again by
itself. A withdrawal or block an administrator made at the broker reaches
pledge over its connection and has the same effect.

**The broker.** pledge connects to the broker over TLS, checks the broker's
TLS certificate against the TLS root it was given (any certificate pledge can verify; the approvals CA's key is the anchor for
signatures only), and signs in with
its connection key. Whatever arrives as the broker's own word (a block, a
withdrawal, a renewed certificate, the names of the person's groups) pledge
accepts only with a signature by the key the approvals CA certified as `broker`.
A request passed on needs no such signature: it carries the service's.

**Stage 2 as built (step 6).** `config.json` has a `broker` member (`address`
host:port, `server_name`, `tls_root` a PEM, `site_ca` a public key line that is not
the key material of the TLS root; and, both optional and written by `pledge setup`,
`ssh_ca`, the site's SSH CA, a third key that is neither of the two, without which no
service entry is used, and `site`, the site's name). With it `pledge serve` needs a `person`.
Where a `connection` key counts (where none does: section 7) it keeps one TLS 1.3
connection to the broker on a thread of its own, signing in with that key over what
both ends export from the connection; it reconnects after 1 s, doubling to 60 s with
jitter. What it does with the broker's word:

- A `standing` counts only if it verifies as `broker` against `site_ca`, is for
  this person and this connection, and is newer than the last one. `blocked`,
  `blocked_keys` and `withdrawn` only restrict, at once, and are kept in
  `broker-state.json` so that a restart does not forget them; a request that waits
  is refused `blocked` or `delegation-withdrawn`. Certificates of the person's
  approval keys are each checked by pledge against `site_ca` and are re-checked
  when the file is loaded; an approval then carries the certificate instead of the
  bare key. Groups are shown, decide nothing and are not trusted from disk.
- **The site CA's revocation list** (`tls-crl`, `doc/approval-formats.md`, section 15; the record
  `doc/adr/a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle.md`). pledge keeps it only if its form is right, its
  issuer is the subject of `broker.tls_root` and its signature verifies under that certificate's key, and only if its `CRLNumber` is
  higher than that of the list it holds (the held list counts only while it verifies under the current root). One that is not kept
  leaves the held one and is recorded (`tls-crl-refused` with the reason, `tls-crl-ignored` for an equal or lower number); a
  `tls-crl` from a broker is never an error of the connection. The kept list is in `broker-state.json` (`tls_crl`, one PEM
  block), so a restart keeps it; a deleted state file widens until the next sign-in sends it again
  ([pledge-state-files-against-a-file-alone-widens-nothing](adr/pledge-state-files-against-a-file-alone-widens-nothing.md)).
  It is used in two places. **Every bundle** `agents start` makes has it as the member `tls_crl` (`crates/p-act/doc/pact.md`), when
  the bundle has a `tls_root` it verifies under, also while the broker cannot be reached and with the list long past its time. And
  every **connection to the broker** looks the broker's own certificate up on it: a list that revokes the current certificate means
  pledge cannot connect, which is right, the site issues another. A list past its `nextUpdate` is used and said so in
  `pledge status` (`tls revocation list: number N, made T, next update T`), and stops nothing by being old.
- A `carried` of `service-v1@procession` is a service's entry ("The services pledge
  knows", below), if `ssh_ca` is there. Without it, and in any other namespace, it is
  ignored, and that is said once on a connection.
- **The release the site pins** (`client_release` of the standing) decides nothing.
  Where its tag is not the one this pledge was built as, the person is told on
  pledge's terminal in the words of `pledge setup` (with no URL; a build that is no
  release says so), the record has `release-pinned`, and `pledge status` shows it as of
  the last standing. Each tag is told and recorded once, also across restarts: the
  latest 32 are remembered in `broker-state.json`.
- A request from the broker is answered on the connection and recorded with
  `via: broker`. A lost connection cancels nothing: the broker sends it again and
  it is answered from what pledge kept.
- `agents start` registers the delegation with the broker before the bundle is
  handed over. No connection, no answer or `unavailable`: refused,
  `broker-unavailable` ("the broker could not take it, try again"); any other
  reason: `broker-refused`. A delegation is never issued for pledge alone.
- **The broker cannot clear right now.** `not-ready` (with `reason`: `certificate`, `directory`, or any other word, read as
  unknown and not an error) puts pledge in one state: connected, no standing. It issues nothing, keeps the restrictions it has
  on disk, shows groups "as of" from disk, still sends and re-sends withdrawals; a standing the broker sends by itself ends it
  (no new sign-in), and the standing's `n` is kept meanwhile, so the first standing after it continues from the last. Entering
  it is recorded once, with the word for the reason (`broker-not-ready` for the certificate, `broker-directory-stale` for the
  directory, `broker-not-ready-unknown` for any other), and the person is told once. On entering it the dialogs open for
  requests that came only through the broker close: no answer, nothing stored, one record entry each (`request`, result
  `closed`, with `why`); the broker sends them again with the standing if their deadline allows. Requests that came over
  `service.sock` are untouched.
- **Silence.** pledge pings every 30 s; if it has received nothing at all (anything counts, not only the answer to a ping) for
  90 seconds it closes the connection and makes it again.
- **Refused sign-ins and `superseded`.** `error signin`, `error blocked`, and `error superseded` (another program signed in
  with this key) are each recorded once per entering (`broker-signin-refused`, `broker-signin-blocked`,
  `broker-superseded`) and told once to the person, and the connection is tried again about every 60 seconds (the ceiling of
  the ordinary backoff), never from 1 s: two pledges with one key would otherwise throw each other out for ever. `error
  signin` and `error blocked` on a connection that is up are the same refusals as at the sign-in: the broker closes a link
  with `signin` when the person is no longer active, and with `blocked` when the key it signed in with becomes blocked.
  Neither is a protocol error, and since that sign-in had been taken, it is recorded and told even after an earlier
  refusal. A `blocked` heard either way is kept as a restriction like one from a standing; `signin` and `superseded`
  change nothing kept. Any other `error` code pledge does not know ends the connection as a protocol error, with the
  ordinary backoff.
- A withdrawal is local at once, then told to the broker and followed:
  `not told`, `not stored yet`, `stored` in `pledge agents list`; sent again at every
  sign-in and at most once a minute until the broker says it stored it.

**The services pledge knows.** A service signs an entry: its host, its name,
its URL (`doc/approval-formats.md`, section 13). The broker carries it; pledge
verifies the whole of section 13 against `broker.ssh_ca` and keeps the latest
of each host and name.

- **Only a verified and stored entry is used**, and nothing else the broker
  carries says where a service is or which key is a host's. What is verified
  is written to `services.json` first and used only then; an entry that cannot
  be written is not used.
- **It is judged again at every use**, by pledge's own clock: the host's
  certificate is valid, and `at` is not more than the tolerance ahead. One that
  lapsed is not used and not offered. It stays, because its `at` keeps an older
  entry out; nothing takes an entry out of the store. A request is judged against
  the entry in force as it arrives: a newer entry that replaces the host's key
  while the request waits does not touch it.
- **The store**, `services.json` in the state directory: atomic, synced, 0600,
  refused whole if it cannot be read or breaks its form (pledge then does not
  start, as with its other state files: it could let an older entry in). It
  holds what was verified, the narrowable positions among it, not the entry's
  bytes, and what it was verified for:
  the SSH CA's key, the person, the site. Under any other of the three nothing
  of it is used, its `at`s included, and the first entry taken replaces it. A
  start does not verify it again, and uses its URLs and keys as they stand:
  whoever can write it can write `config.json`. Its narrowable places it does
  not use: no signature of the person covers either file, and a place moved in
  this one would move a narrowing to another parameter of the real service's
  own request. A carried entry with the same `at` as one only read from the file
  is verified and taken like a later one; the broker carries every entry at
  every sign-in. Until it has, a request under a narrowing of that service is
  `unavailable` and `agents start` takes no narrowing for it.
- **Bounds of pledge's own**: 512 services, 8 of one host, a name of at most 64
  characters, 1024 entries that wait to be verified. A further one is refused;
  it comes again with the next sign-in. A full store still takes a later entry
  of a service it has.
- **Nothing waits for the verifying but a request.** The thread of the
  connection reads an entry, drops one that is not later than the one held
  (but for the case under "The store"), and queues the rest. One thread verifies them in the order they came, 32 between
  two writes of the store. A request from the broker is held, and judged once
  the entries that came before it are through. While it is held it can be
  cancelled, closed or refused like one that is shown, and at its deadline it
  is expired. Requests on `service.sock`, dialogs and the connection wait for
  none of this. `agents start` from entries waits for them up to 10 seconds and
  is then refused, rather than offering the part that is verified.

**Which key is a host's.** A request is verified with the key in the entry of
exactly its host and service, if that entry is good now; else with the key
`hosts` in `config.json` has for the host. The entry of another service of the
host is never used in its place: two services of one host can hold entries with
different keys while the key is being replaced. Where the person's file and the
site have different keys, neither is guessed right: the request is refused
`service-mismatch`, the record says why, and the person is told once for each
host until pledge exits. That is compared with the entry of the request's own
service, and, where it has none that is good, with the good entries of every
other service of the host.

**The services of an agent.** The options of `agents start`, else `services` of
`config.json`, else the entries. `--service host/name=url` is the person's own,
as the file's are; `--service name@host` names an entry that is good now. Not
both in one start, because a bundle has one TLS root: for entries it is the
broker's, and `--tls-root` is refused; the `tls_root` of `config.json` is not
used for them. With none named they are all that are good now. More than a
bundle takes, 256 or too many bytes, is refused (`too-many-services`), and so are
a name that is none of them (`unknown-service`) and none at all (`no-services`).
It is never a part of what was asked for. `pledge serve` chooses them: the
command line sends names.

## 5. Dialogs

- One at a time.
- Where `config.json` names a dialog program (section 8), the questions are
  asked in its window ([`doc/dialog-protocol.md`](doc/dialog-protocol.md)),
  and `pledge serve` needs no terminal for them. The window cannot approve:
  a request is shown with one button, which declines. The question of a
  setup and of `agents start` is shown with a second button that goes on to
  the key holder's check, and the touch is the yes; a button is only the step
  before it, and a delegation and a setup keep their two steps. The question
  about an unknown program has a button each for admitting it once, for
  admitting it generally (only where section 3 allows it, and only where the
  key holder asks, since a click can be sent by a program as well as by a
  person: the answer takes effect only after a presence check of the key
  holder's that names the program) and for blocking it, and the one that
  declines. A question the window cannot ask, for lack of a key holder that
  asks, stays on the terminal; without a terminal it cannot be asked
  (`unavailable`). One at a time holds across the window and the terminal.
- Text comes only from what was checked: for a login, the parsed bytes and
  the verified host; for a request, its fields and the host that signed it.
  Nothing is shortened or altered; what cannot be shown as it is, is refused
  (section 4, step 3).
- What a requester says about its reasons is shown as its claim, apart from
  the rest.
- The system's presence prompt, where a key enforces the check, carries at
  most 300 characters: the key holder's fixed words first, then for a request
  the service, its host and the action; for a login the user and the host; for
  a delegation the person, the number of groups and the validity. Never a
  parameter or the claim. What does not fit is refused, never cut (ADR
  `presence-prompt-names-what-is-asked-and-never-cuts`).
- The question of a setup shows the site, the person, the broker's address and
  TLS name, and the fingerprints of the anchors, the fourth being `vpn.client_ca`
  for a bundle with `vpn` (field `VPN client CA`), as
  `openssl x509 -fingerprint -sha256` and `ssh-keygen -l` print them; where
  the keys there are are named again, also the four keys' fingerprints; for a
  bundle with `backup`, the login of preserve's backup key (`backup.user` on
  `backup.host`), the host key's fingerprint and, where the key is there, its
  fingerprint. The
  two questions begin with different words (`set up pledge for`,
  `name the four existing keys of`). For a bundle with `vpn` the first line
  says too whether the VPN key is made or the one there is used; for a bundle
  with `backup` it says so where preserve's backup key is made. It closes
  after 60 seconds, and when the command that asked for it is gone.
- A dialog for a request closes at the request's deadline, and the request
  is recorded as expired. A dialog for a login closes after 60 seconds, and
  the signing request is refused.
- A local program that the person declines three times within ten minutes is
  refused without a dialog for ten minutes, and the person is told.

## 6. The record

Every signing request and every request, with the time, who asked (the
program's identity; or the agent, its delegation and the service), what was
asked in the dialog's words, the answer, and the key that signed. Refused
and expired ones included.

`approved` means that this machine signed, not that the action was done;
the record and `pledge history` say so in those words. What ran is in the
service's own log (for p-robe its syslog lines, which carry the call's
identifier, so the two can be joined).

A request that waits (queued, or shown in a dialog) gets an entry `received`
when it arrives, with the call's fields and the request's hash: no record,
no dialog. Its answer is a second entry that names the hash. A request
answered at once (automatic, refused) has one entry. When `pledge serve`
starts, every `received` without an answer gets an entry `lost`, with the
time pledge was down if it can tell. So a request ends as one of six:
approved, declined, refused, expired, cancelled, lost. A request whose
submitter goes away at or after its deadline, or within 2 seconds before it,
is `expired`; earlier it is `cancelled`.

A setup has one event `key-created` for each key, as `pledge keys create` has,
and one event `setup`: site, person, the invitation's id, the bundle's hash,
the broker, the fingerprints of the three anchors and of the four keys,
`backup` (whether the bundle had it) and, where it had,
`backup_host_key` (the fingerprint of its host key) and `backup_key` (that of
the bound key the request names). A setup
that ended after it began to make keys has the event `setup-unfinished` with
the reason. A request that names the keys there are again has one event
`setup-again`, with the members of `setup`. A VPN key that a setup made and
wrote has one event `vpn-key-created`, after the entry of the setup. A VPN
key that was retired has one event `vpn-key-retired`: the site, where
`vpn/site.json` names it, and whether a certificate was kept for it. A VPN
certificate that was taken has one event `vpn-certificate-taken`: site, person,
the fingerprint of the person's certificate as `openssl x509 -fingerprint
-sha256` prints it, its start and end, and its identities. On a Mac the profile
written for it has one event `vpn-profile-written` after that one: site, person,
the same fingerprint, the certificate's start, and the identities it names. A
certificate that a renewal got has the event `vpn-certificate-renewed`, with the
members of `vpn-certificate-taken`, in its place, and then `vpn-profile-written`
as for a taken one. A renewal that the signer refuses, or whose answer fails a
check of section 14, has one event `vpn-renewal-refused`: the site and the
reason, bounded. No entry holds the one-time code or a tag made with it, a certificate, a key or the
password of a profile.

A service entry that is taken has one event `service-entry-taken`: host, name,
url, the fingerprints of the host's and the service's key, `at`, and the hash of
the entry's document. One that is refused has one event `service-entry-refused`:
the hash, a `code` of a closed list, and the host and name it claims, which
nothing verified. The codes are those of `p_act::EntryFault` and, pledge's own,
`malformed`, `name-too-long`, `list-full-host`, `list-full`, `queue-full` and
`not-stored`. The same entry is recorded once for a code until pledge exits, not
at every sign-in; after 128 refusals one entry with the code `more` ends them
until then. An entry that is not later than the one held has none. One with the
same `at` as an entry only read from `services.json` is verified, and has an
event if it is refused, or if it is taken and says something other than the
file did. No event
holds an entry's bytes. `release-pinned` has the tag, and this pledge's own
release and commit.

The time of an entry is the machine's clock at the moment the entry is written, under the lock that orders entries; the order
is `seq` and `prev`, and a time earlier than the entry before is reported by `pledge history --verify` as a notice ("the clock
went back by ... at entry ..."), not as a break: only a `seq` that does not follow, a `prev` that does not match, or a line that
cannot be read fail the verification.

Kept for a year, readable with `pledge history`, which names the file it read on standard error and, with `--verify`, says in words that the record verified. Each entry carries the hash
of the one before it, so that removing or changing one in the middle shows;
entries older than a year are removed from the start without re-hashing what
is kept, so the first one kept cannot say so itself: `pledge history` says it
from that entry's `seq`, and a `trimmed` entry after what is kept says
how many went and up to where (ADR `record-is-a-chain-of-raw-lines`). When none is kept, the next entry
takes its `seq` and `prev` from the last one removed. The record is trimmed when `pledge serve`
starts and about once a day while it runs, by the wall clock, so that time the machine slept counts. An unfinished
last line is cut off at the same moments, and a `repaired` entry says so. Both go into a new file: what is kept and
then these entries are written and synced before a rename puts it in the record's place, and the directory is synced
after that. So a crash, or a write that fails, leaves the record as it was or one that says what it does not hold. A
start that cannot write it is refused; a trim that cannot while `pledge serve` runs is tried again a day later. The
record protects against forgetting, not against someone who controls the person's account.

## 7. Structure

```
ssh, git, ... ────┐  SSH agent protocol
preserve ─────────┼──> agent.sock ──> reader ──> key holder (signs)
                  │     (parses, identifies the program)    ▲
pledge CLI ───────┤                                         │ decided
desktop app ──────┼──> control.sock ──> pledge serve ───────┘
                  │                       ├─ rules, delegations, used calls
local service ────┴──> service.sock ──────┤─ dialogs
   (stage 1)                              ├─ record
                                          └─ connection to the broker
```

`pledge serve` binds the three sockets one after another and prints
"serving" only when all three are bound. That line, or all three sockets
taking a connection, is what anything that waits for pledge may rely on; one
socket taking a connection says nothing about the others.

A socket's path is limited by the system (103 bytes on macOS, 107 on Linux).
The longest socket pledge binds is the private SSH agent socket of an
issuing, `issue-<16 hex digits>/issue.sock` in the socket directory, bound
only when a certificate is issued. `pledge serve` refuses to start (exit
code 3) if the socket directory's path leaves no room for it, and names the
limit, the directory and `--socket-dir`.

- **The process that holds the keys parses nothing.** Signing requests and
  requests are read and checked in a separate process without access to keys;
  the key holder receives what to sign and with which key. This keeps a parser
  bug away from the keys. It does not protect against a reader that is taken
  over: the key holder signs what it is given. The one key the reader makes
  and reads itself is the VPN key (section 2), during a setup.
- **With a key holder that asks there are two of them** (ADR
  `mac-process-split`): `pledge serve` starts the program twice, or connects
  to the two services of the Mac holder (section 8), one process
  for the keys with a presence check and for the checks that end in no
  signature, one for the keys without. Each answers one call at a time, so a
  prompt that waits for the person holds up no automatic approval, no sign-in
  to the broker and no bound key. A key is with the holder of its protection,
  as that holder lists it: pledge takes from each holder only the keys of its
  kind, and makes, uses and retires a key there and nowhere else.
- Three sockets. `agent.sock` speaks the standard SSH agent protocol, so
  every SSH client works unchanged. `control.sock` is for pledge's own
  command line and desktop app, checked by code signature; it has a rule per
  command and peer, by which p-reserve's Mac app is admitted for exactly
  `keys.list`, `status` and `backup.target`;
  the p-reserve daemon calls no command there and asks for its target over an
  XPC service of its own (ADRs
  `mac-apps-written-new-without-atticus`,
  `a-mac-gets-its-backup-target-from-the-site-bundle`,
  `preserve-asks-pledge-for-its-target-over-xpc`; below). `service.sock`
  takes requests from services on the same machine, in the broker's place;
  it exists for stage 1 and for a machine without a site. **All three drop a
  connection whose peer credentials cannot be read**: no request is handled
  for it, the peer is told nothing (the connection ends; a service gives its
  agent `unavailable` and nothing more specific), and pledge writes one line
  on its standard error, at most one per ten seconds per socket with a count
  of those held back, never a record entry. `agent.sock` and `control.sock`
  also drop a peer that is another user; `service.sock` takes any user the
  file mode lets in (a service runs under an account of its own).
- pledge is started as a job of launchd in the person's session. Built: the package's third launch agent
  (section 8, "The package's form").

**The rule per command and peer** (`src/control_rules.rs`). The program that connects to
`control.sock` is the connecting process by its own code signature, never one that started it
(section 3, "Who a program is"). Two cases, by the pledge that serves:

- **A release's pledge**, signed with a Developer ID under the identifier
  `de.c-it-work.procession.pledge`, admits only programs of its own team, by identifier, whose
  signature the system holds valid with the hardened runtime and nothing that lets code in:
  `de.c-it-work.procession.pledge` (the command line) and `de.c-it-work.procession.pledge.app`
  may call every command; `de.c-it-work.procession.preserve.app` may call `status`, `keys.list`
  and `backup.target`; `de.c-it-work.procession.preserve` (the daemon and its command line) may call
  no command (ADRs `a-mac-gets-its-backup-target-from-the-site-bundle`,
  point 4, `a-macs-backup-key-travels-in-the-enrolment-request`, point 4, and
  `preserve-asks-pledge-for-its-target-over-xpc`, point 3). Every other command of the app, and every
  command of the daemon, `keys.create` and `backup.target` among them, is `refused` before anything is
  asked.
  Any other connection is dropped like one whose peer credentials cannot be read: one throttled
  line on the standard error, nothing told to the peer. A bound key is made for a name that a
  signature gives and for no path.
  Whether a pledge is a release's is also built into it (section 8, "The package's form"): such a
  pledge whose own signature cannot be read, or does not read as above, does not serve. It ends at
  its start with one line on its standard error, before it makes a directory or a socket, so that no
  result of that read gives a release the development form (ADR
  `a-release-build-never-takes-the-development-form` in `doc/adr/`).
- **Any other pledge** (the development form: a build from the checkout, or one signed otherwise,
  that was not built as a release's) keeps
  the rule it had: every program of the person's own user may call every command. It says so at its
  start.

The rule is no approval: what widens something keeps its own check on the command. preserve's two
programs call no command that widens anything. For preserve's app `status` holds only `version`, `release`, `commit` and `protocol`.
The table of commands is `control_rules::COMMANDS`; a command is in it with whether preserve's app
may call it.

With the rule closed, a command has no client but pledge's command line and pledge's app, so
every command a person needs has a verb: `vpn.certificate` is `pledge vpn take FILE` (section 7). The hand
test of the VPN (`mac/hand-test/vpn-run.sh`) takes its certificates with that verb, as a person does; its
one program of its own, `mac/hand-test/chain-pem.pl`, reads a file and opens no socket.

**Who answers on `control.sock`: a limit, accepted** (ADR
`pledges-front-ends-trust-whoever-answers-on-control-sock`). The rule above is
pledge's check of its callers; no front end checks pledge.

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

**What `control.sock` gives an app**, against the ten requirements of the ADR
`mac-apps-written-new-without-atticus`:

- **`status`** gains `protocol`: `schema_version`, the `commands` this peer may call, whether it may
  subscribe to `events`, the `jobs` it may start (`setup`) and the `record_page` limit. A front end
  that is older or newer than its pledge reads it (point 9).
- **`record`**, `{after?, limit?}`: the record's entries with `seq` above `after` (none given: from
  the start of what is kept), at most `limit` (1 to 200, default 100) and about 64 KiB, as the
  record holds them; `next` is the `seq` to give as `after` for the next page, null at the end.
  With every page come `starts_at` (where the kept entries start, null if from the first),
  `breaks` (up to 20 places where the chain does not hold, `line` and `problem`), `breaks_total`
  and `clock_back`. An entry too large for a line is `{seq, too_large: true, bytes}`. The file is
  read and verified for each page (20,000 entries, 10.7 MB: 59 ms in a release build). The path is
  pledge's; no client names one (point 1).
- **`events.subscribe`**: after the reply, whose `seq` is the last entry written before it, every
  entry of the record as it is written, as `{type: "event", name, seq, data}` (`name` is the
  entry's `event` or its `type`, `data` the entry as `record` gives it), and the changes of jobs as
  `{type: "event", name: "job", data}` with no `seq`, and the state of the VPN as
  `{type: "event", name: "vpn", data}` with no `seq`: `data` is the whole of `status.vpn`, sent whenever
  that is another than it was (a setup that keeps the bundle's `vpn`, the commands `vpn.certificate`,
  `vpn.profile` and `vpn.retire`, the look `pledge serve` takes at a renewal every five minutes; the
  renewal's state, `due` and `expired` included, has no record entry of its own). Every fact in an event is also in a list or
  the record: a front end reads state, subscribes, and after a gap reads `record` from the `seq` it
  last saw (point 2). Events go to every subscriber (point 7). A subscriber with 256 events waiting
  is dropped, never waited for: it gets `{name: "lost"}` after what was waiting, and may subscribe
  again. A connection that does not read for ten seconds is closed.
- **Jobs** (point 6): `setup` is a job. Bound to its connection, as it was, the reply comes when it
  ends, holds what it always did and `job`, and closing the connection cancels it. With `job: true`
  in its arguments the reply is `{job}` at once and the setup goes on without the connection.
  `jobs.list` holds the running jobs and the last 16 that ended: `job`, `kind`, `state` (`running`,
  `done`, `failed`, `cancelled`), `step` (`starting`, `checking`, `asking`, `making`) and, where it
  ended, `data` or `error`. `jobs.cancel {job}` cancels a running one (`not-found` for one that
  ended); the question it waits on closes and nothing is made. The table is in memory: a restart
  of `pledge serve` ends every job.
- **`keys.list`** gains `presence_by` for each key: `key` where the key enforces the check at each
  signature (a front end can decline and never approve), `pledge` where pledge's own dialog asks
  (a shared, confirmed or delegation key without that protection), `none` where nobody does
  (point 4). `protection` stays.
- **`vpn`**, in `keys.list` and `status`, says in codes what an app words: `keys.list`'s `vpn` has
  `usable`, `certificate` and `not_after`, and where the key cannot be used `code`, `bad-vpn-key`
  for the key and `unavailable` for what pledge keeps of the VPN, beside `problem`, the sentence
  for the terminal. `status.vpn` has `code` (`unavailable`) beside `problem`, in the same two places
  it has one (the VPN and its profile), and `renewal.cause` beside `why`, the sentence: `scheduled`
  has none; `due` is `not-tried`; `retrying` is one of `unreachable` (the signer was not reached),
  `timed-out` (no answer in 90 seconds), `unexpected-status` (an answer that is none of the two a
  renewal is answered with), `tls` (the connection failed), `local` (what pledge keeps, or the
  bundle's signer address, cannot be used); `refused` is one of `rejected` (400, 401, 403 or the
  alert `access_denied`), `revoked`, `expired`, `unknown-certificate`, `bad-certificate` (the TLS
  alert that names it); `unusable` is the code of the check the answer fails, as `vpn.certificate`
  gives it (`other-site`, `other-person`, `not-newer`, `bad-vpn-certificate`); `expired` is `ended`.
  `status.vpn.profile` has `old_ends` beside `waits`: the end of the certificate the installed profile was written
  for, as a timestamp where the profile waits and pledge kept it, else null; an app words "install it before DATE"
  from it (the notification of point 4 of the ADR `what-the-mac-apps-gain-for-the-next-candidate`).
  The sentences `why` and `problem` are for pledge's terminal; an app words from the codes.

**pledge's app** ([`mac/apps/`](../../mac/apps/README.md)) is such a front end: keys, the VPN,
programs, delegations and the record. It can make a shared key, retire a key, admit, block or forget
a program and withdraw a delegation; what widens keeps pledge's own check. For the VPN it takes only
what pledge gives in codes (`status.vpn`, `keys.list`'s `vpn`, the event `vpn`) and calls the three
commands there are, `vpn.certificate` with a file of at most 16 KiB it read, `vpn.profile` and
`vpn.retire`; it words every state itself and shows no sentence of pledge's (`why`, `problem`,
`told`) and no path. The profile is installed in System Settings by the person, as from the command
line. preserve's app calls no `vpn.*` and hears nothing of the VPN. *As built*: its socket client and
what it makes of the answers are checked on Linux against a real `pledge serve` of the development
form; its SwiftUI views have never been compiled and nothing of it has run on a Mac. The Mac
package has it as `/Applications/pledge.app`, signed under `de.c-it-work.procession.pledge.app`
with the hardened runtime and no entitlement ([`doc/mvp-install.md`](../../doc/mvp-install.md),
section 2): built against stand-ins, never made on a Mac. The package has preserve's app too, as
`/Applications/preserve.app` under `de.c-it-work.procession.preserve.app`, made the same way. Like the command line it does not check who answers
on `control.sock` (above, "Who answers on `control.sock`").

**`backup.target`**, no arguments: where this person's Mac backs up, as the last setup from a
bundle with `backup` kept it (ADR `a-mac-gets-its-backup-target-from-the-site-bundle`): `site`,
`person`, the members of the bundle's `backup` (`doc/approval-formats.md`, section 10; `retention`, the site's
retention for this Mac, only where the bundle sets it, never `null`) and
`host_key_fingerprint` (`SHA256:...`, the form the host of a bound key is fixed in). Where pledge
keeps none: `no-backup`. Where what lies there is not what pledge wrote: `unavailable`, and a line
on the terminal of `pledge serve` says why. It asks nothing, makes nothing, writes no record entry
and names no file. It has no command-line verb: its clients are p-reserve's programs, the app on
`control.sock` and the daemon and command line over the XPC service below.

**The XPC service for the backup target** (macOS; ADR `preserve-asks-pledge-for-its-target-over-xpc`
in `doc/adr/`). A release's pledge serves p-reserve's engine `backup.target` over the Mach service
`de.c-it-work.procession.pledge.target`, which the property list of its launch agent names beside the
bound key service, so that p-reserve can set the requirement on pledge on its connection: no socket
path says who answers. The listener requires of a sender what the bound key service requires
(section 3, rule 3), and pledge judges the connection's process in the same way before it answers.
One message is one request, the command `backup.target` without arguments as a line of `control.sock`
holds it, and the one message back holds the reply `control.sock` gives, `no-backup` included. Any
other message, another user's connection and a process that fails the judgement end the connection
with a line on the standard error. A pledge that is not a release's serves no such service. *As
built* (`src/target_service.rs`): tested on Linux against a model of libxpc, never run on a Mac.

**Setting pledge up.** `pledge setup BUNDLE` is a command of `control.sock`,
answered by the running `pledge serve` (ADR
`control-sock-client-holds-no-decision`). The formats are
`doc/approval-formats.md`, sections 10 to 12.

The command line reads the bundle's file, at most 512 KiB. It asks for the
one-time code on the terminal without showing it, and from nowhere else: with
a standard input that is no terminal it is refused, and no argument and no
variable carries it. It opens the bundle itself, for the names of the file it
will write and for the pinned release; what it finds there decides nothing
that `pledge serve` does not decide again. A bundle with a member this pledge
does not know is refused whole, as before (exit 4, nothing made), but the
refusal says why: it names the member, and where the bundle's `release.tag`
(read once the tag verified) is not this pledge's own release, that the bundle
is made for that release, naming both, and that the release is to be installed.
A person told so can tell a bundle made for a newer pledge from a damaged one.
It makes the file
`<person>-<site>.enrolment` beside the bundle (exactly 0600, never in the
place of a file that is there) before it sends anything, and removes it again
if nothing comes of the setup. It sends the bundle's bytes and the code; no
path goes with them and none comes in the reply. The code is overwritten after
its use wherever the crates in use allow it: not in the socket reader's buffer
and not inside the JSON reader and the HMAC key.

`pledge serve` then, in this order:

1. the code's form, the tag, and only then the document. A wrong code and a
   changed bundle are one refusal (`tag-mismatch`): the tag tells no more;
2. `expires` by its own clock; `config.json`, both as it was read at the start
   and as it lies there now; which of the four purposes has a key that pledge
   made (section 2, "Which keys are pledge's"; none: it goes on here, unless a
   `vpn/key.pk8` is there, which refuses a first setup, `already-exists`, section
   2 "What ends a VPN key"; each exactly one: "Setting pledge up again" below;
   else refused, `already-exists`); for a bundle with `vpn`, whether a `vpn/key.pk8` that is there
   can be used (`bad-vpn-key`, section 2); for a bundle with `backup`, whether
   this pledge can make preserve's bound key (a release's pledge with a key
   holder, else `unavailable`; below); whether the broker's TLS root and
   name can be used. `config.json` must not name another person, site, broker
   or anchor, must not be a symlink and must be readable. An anchor is
   compared as the key or the certificates it is, not as text;
3. one presence check, which names the site, the person and the four purposes,
   and for a bundle with `vpn` says whether the VPN key is made or the one
   there is used, and for a bundle with `backup` names preserve's backup key
   and its login (ADR `presence-for-acts-without-a-signature`). With keys in
   files it is the question on the terminal. With a holder that asks, the
   question comes first and the holder's check after it, with the words handed
   in; neither alone is enough. The holder's words name the four purposes only,
   also for a bundle with `vpn` or `backup`: the question names the VPN key and
   the backup key. Making the keys and signing the request ask
   nothing more, since the connection key is one that does not ask;
4. under the lock that every key is made and retired under: whether the command
   that asked is still there (else nothing is made), the keys as the holder
   lists them now, and everything of point 2 once more; a VPN key that appeared,
   went or became another while the question was open is refused (`changed`),
   and so is preserve's bound key;
5. the new configuration, written beside the old one and synced: what lies
   there with `person` and `broker` replaced, so that every other member stays.
   A configuration pledge would not start on is not written;
6. the four keys, each through the holder of its protection, written down as
   pledge's own and with its event: Ed25519 with keys in files, P-256 from a
   key holder that asks, which makes nothing else; for a bundle with `vpn`,
   where pledge holds no VPN key, that one too (section 2), not yet written;
   for a bundle with `backup`, preserve's bound key (below), with its event;
7. the enrolment request, which names exactly the four keys that point 6's
   `create` returned and, for a bundle with `vpn`, holds the VPN key's signing
   request (`vpn_request`), and, for a bundle with `backup`, the bound key's
   public half (`backup_key`), signed by the connection key, read back;
8. the record entry `setup`. Without it there is no setup. Then, for a bundle
   with `backup`, the backup target is kept (below), and a VPN key that
   was made is written, with the event `vpn-key-created`: no request goes out
   over a key that is not kept;
9. the new configuration in the old one's place by a rename, synced, 0600;
10. the running pledge takes `person` and `broker` from it (its other members
    stay as they were read at the start), drops certificates kept for keys of
    before, and starts the connection to the broker, unless one runs;
11. the reply: the request's bytes.

**What a setup keeps of the VPN.** For a bundle with `vpn`, after the VPN key
(point 8, and in a setup again) pledge writes `vpn/site.json` beside it: the
site, the person and the bundle's `vpn` members, of which the checks of a
certificate need `client_ca` and `domain`. A setup again from a bundle that says
the same writes nothing new; one whose `vpn.client_ca` is another certificate
than the kept one, compared as the certificate it is, is refused
(`other-anchor`) and nothing is written; one that says another `server`,
`remote_id`, `domain`, `signer` or `key_exchange` (left out in a bundle, `classical`, and so in a
file of before the member) replaces the file. A bundle without `vpn`
compares nothing and leaves the file as it is, and a first setup compares
nothing. Both files of `vpn/`
are exactly 0600 in a directory of mode 0700, written atomically and synced; a
file that is not as pledge wrote it, or a directory that is not the person's
alone, is not used.

**What a setup keeps of the backup.** For a bundle with `backup`, after the
record entry of a setup or a setup again and before the VPN key, pledge writes
`backup/site.json`: the site, the person and the bundle's `backup` members,
exactly 0600 in a directory of mode 0700, written atomically and synced; a file
that is not as pledge wrote it, or a directory that is not the person's alone,
is not used. A setup again from a bundle that says the same writes nothing; one
that says something else replaces the file, and its entry `setup-again` names
the host key. A bundle without `backup` leaves the file as it is. pledge makes
no repository password for the backup: that is p-reserve's. A `backup/` that is
there and is not the person's alone refuses a bundle with `backup` before
anything is asked (`unavailable`).

**preserve's bound key** (ADR `a-macs-backup-key-travels-in-the-enrolment-request`).
For a bundle with `backup`, and only then, the enrolment request names it as
`backup_key` (`doc/approval-formats.md`, section 12), so that the site takes it
as it takes the four keys: under the code's tag and the connection key's
signature, and where the administrator compares in person, with the fingerprint
`pledge keys list` shows on the line that begins `bound`. The key is for the
program `signed:<team>:de.c-it-work.procession.preserve`, where `<team>` signed
this pledge, to log in as `backup.user` on the host whose key is
`backup.host_key`; pledge makes it in the key holder, P-256, one that does not
ask. A pledge that is no release's cannot name preserve so, and one with keys in
files makes no such key: both refuse a bundle with `backup` before anything is
asked (`unavailable`). A first setup makes it. A setup again names the one
pledge holds for that program and login, of several the last made; where it
holds none that can be used (the site added the backup later, the account or the
provider's host key changed, the key ended or was retired), it makes one. A key
for an earlier login stays, is offered for that login only, and the person
retires it. **A bound key that has to be replaced alone takes a new invitation
and a setup again**: no other way brings a new one to the site.

**For a release's notes.** A pledge that sends `backup_key` is pinned at a site
only after the site project's reader takes the member: a reader that does not
know it refuses the whole request.

**What a failure leaves.** Up to and including point 5: nothing (a crash there
can leave `config.json.new`, which the next setup removes). In points 6 to 9:
some or all of the four keys, perhaps the VPN key and preserve's bound key, and
a `config.json` that
does not name the broker (`unfinished`). A VPN key that is there stays when
the four are retired, and a first setup after that is refused until it is
retired too (section 2, "What ends a VPN key"). If in 9 only
the directory's sync fails, after the rename, it is `unfinished` too, but
`config.json` names the broker already: the running pledge does not take it, a
restart does. After 9: a pledge that is set up, also if the reply is lost.
From point 6 on pledge undoes nothing: it deletes no key by itself. After an
unfinished setup a second one makes nothing and says which keys there are
(`already-exists`); they are retired with `pledge keys retire`, while
`pledge serve` runs, and the setup run again. (Where `config.json` names a
broker and no connection key counts, `pledge serve` starts all the same,
without the link to the broker: it records that at each such start
(`broker-link-not-started`) and says on its terminal what to do. To pledge it
is then a broker that cannot be reached. A setup starts the link on the
running serve, point 10; a key that `pledge keys create connection` makes is
used from the next start. A broker without a `person`, or a `broker` member
pledge cannot use, still stops the start.) After 9, also if the reply was
lost, the same command answers the same bundle again with the keys that were
made. If the request cannot be written into its file after all, the command
prints it: it holds public keys and a tag.

Afterwards the command says which file to send to the administrator, and says
it when the site has pinned another release than this one. It prints the line
that points an SSH client at pledge, `IdentityAgent` with the absolute path of
the SSH agent socket, quoted as `ssh_config` reads it, and where the person puts
it: in `~/.ssh/config`, under the hosts pledge is for. It writes nothing there.
The path is the one `pledge serve` has (from `status`, since this command's
environment can name another); if `pledge serve` names none, the line is left
out. It registers pact
with Claude Code: where a program `claude` is on the `PATH` (absolute entries
only) it prints and then runs, without a shell, `claude mcp add --scope user
approvals -- pact stdio --socket <home>/.pact/work.sock`; else it prints the
line. A failure there does not fail the setup.

**Setting pledge up again.** The same command, for a bundle of the site pledge
is set up for (after an expiry the person is enrolled again). It makes none of
the four keys, replaces and retires none, and writes nothing but a record
entry, for a bundle with `backup` the file above and, where pledge holds none,
preserve's bound key, and, for a bundle with `vpn`,
the VPN files below: `config.json` and the
four keys are byte for byte what they were. For a
bundle with `vpn` its request is over the VPN key pledge holds; where it holds
none, because the site added its VPN later, it makes and writes one. With
preserve's bound key (above) it is the only key a setup again makes. A bound key
it made before something else failed stays, and the next setup names it. It is
this case, and no other refusal of point 2
applies, when

- each of the four purposes has exactly one key that pledge made; a key a
  holder lists and pledge did not write down does not count and is never
  named. Where only some have one, as
  an unfinished setup can leave them, or one has two, it is refused
  (`already-exists`);
- `config.json`, as it was read at the start and as it lies there now, names the
  bundle's person, site, broker (address and TLS name), TLS root, approvals CA
  and SSH CA, every one of them. Without a person or a broker it is refused
  with `already-exists`. A configuration written by hand that names no `site`
  or no `ssh_ca` is refused with `incomplete-config`: pledge adds no anchor
  here, the person writes both into it and starts pledge again, and what they
  wrote is then compared with the bundle;
- none of the four has ended (the holder cannot sign with it any more) or is
  blocked by the broker (`key-ended`): a block ends a key (section 2), and
  naming it again is not the way back. A block of the person does not refuse
  it: pledge may not have heard that it was lifted, and the request widens
  nothing by itself;
- where `vpn/site.json` is there and the bundle has `vpn`, the bundle's
  `vpn.client_ca` is the kept one (`other-anchor`): it is an anchor, and a setup
  again does not change one. A site that replaces its VPN CA reaches a person
  through `pledge keys retire vpn` and a setup again.

Then: one presence check as in point 3, with words of its own, the anchors and
the four keys' fingerprints; point 4, and the four keys must be exactly those
the person was asked about, else it is refused (`changed`: also if a first setup
was asked for and pledge was set up meanwhile, or the keys went); the request,
signed by the connection key there is and read back; the record entry
`setup-again`; a VPN key that was made is written, with its event; what is told
on pledge's terminal (nothing was made, or the VPN key and no other; the
administrator enrols again); the reply. The connection to the broker is left as
it is. A failure anywhere leaves nothing but, from the entry on, the entry: then
a request was made that may not have arrived, and the command can be run again.

The bundle need not be a new one: one that was answered already is answered
again while it has not expired, so a lost request file costs no key. Whether
the site takes it is the site's (it deletes the code once it took one). The
command line is as above, the rule for the file included (a request's file
that is still there is not replaced), and says that nothing was made, or that
the VPN key was and no other, and that the administrator enrols the person
again. It prints the line for `~/.ssh/config` here too. It runs no `claude`,
and prints the line that registers pact.

**Taking the VPN certificate.** `vpn.certificate` is a command of
`control.sock` that takes the file `<person>-<site>.vpn`
(`doc/approval-formats.md`, section 14) as `{"file": <base64>}`, at most 16 KiB
of it. Its command line is `pledge vpn take FILE`, below. pledge serve, under the lock that a
setup writes `vpn/` under:

1. asks nothing of a key holder, in use or named in `config.json`: the VPN key lies
   in its file under every form of keys (section 2);
2. reads `vpn/site.json` and the VPN key (`no-vpn` where there is no bundle's
   VPN or no VPN key; `bad-vpn-key` as in section 2);
3. reads the file with `VpnCertificate::open`: the document, its site and
   person, and checks 2 to 6 of section 14, with the point of the VPN key it
   holds and the start of the certificate kept for that key. The answers are
   `other-site`, `other-person`, `not-newer` (check 6) and `bad-vpn-certificate`
   for any other fault; the terminal of `pledge serve` names the check;
4. on a Mac, writes the profile (below) first, so that a profile that cannot be
   written leaves the certificate untaken and the same file can be taken again
   (`unavailable`);
5. writes `vpn/certificate.json`, 0600, atomically and synced: the chain in
   DER, base64, the point of the key, the start and the end. Then the event
   `vpn-certificate-taken` (section 6);
6. on a Mac, keeps what `pledge status` says of the profile (`vpn/profile.json`),
   makes the event `vpn-profile-written`, lets go of the lock, and hands the
   profile over (below);
7. answers `ok` with the site, the person, the start and end and the identities,
   and `"profiles"`: `"not-built"` on a machine that is no Mac, where the
   terminal says that profiles are written on a Mac only, else `"written"`
   with `profile_file`, `opened`, `trusted` and `told`, the lines the person is
   told, which the terminal of `pledge serve` shows too.

A file that fails anything changes no file and makes no entry. The start is
read from `vpn/certificate.json` at each command, so an older certificate is
refused after a restart too, and a certificate kept for another key than the one
pledge holds is not the one check 6 speaks of.

**Renewing the VPN certificate** (`src/vpn_renew.rs`; ADR `vpn-profiles-on-a-mac`,
"Renewal (P5)"). `pledge serve` looks every five minutes whether the certificate
it holds is due: at two thirds of its life (40 of 60 days) pledge asks the
signer, `vpn.signer` of the bundle, `POST /renew` over TLS with the certificate
(the person's and the intermediate) and the VPN key from `vpn/key.pk8` as the
client's identity, as step-ca renews: the same key and names, new dates. The
signer's own TLS certificate is checked under the bundle's `vpn.client_ca` (the
VPN CA; fundament's answer), at pledge's clock, with TLS 1.2
or 1.3. step-ca answers 201 with `{"crt": ..., "ca": ...}`, the person's
certificate and the intermediate; that answer passes checks 2 to 6 of section 14
against the key and the start of the certificate held (a certificate that does
not start later is refused: `NotNewer`), under the lock a setup writes `vpn/`
under, with the held state read again after the exchange. It is then kept as a
file's certificate is, with the event `vpn-certificate-renewed`; on a Mac the
profile is written again (`vpn-profile-written`, the same writer) and not opened:
a renewal runs with no command of the person's. The terminal says that the
renewed profile waits and that the person has until the old certificate's end to
install it; `vpn/profile.json` records that it waits, and `pledge status` shows
it. Nothing is renewed after the certificate's end: pledge says once that the
person has to enrol again.

What the signer answers is read in one function (`verdict`). A renewal it
refuses (401, 403 or 400, or a TLS alert that names the certificate: revoked,
expired, unknown, bad) is a state of its own: pledge records `vpn-renewal-refused`,
says on its terminal that the person has to enrol again (a new bundle and
one-time code, `pledge setup`, which keeps the VPN key), keeps the certificate
and the profile until they end, and does not try again for that certificate until
`pledge serve` is started again. Anything else (the signer not reached, no answer
in 90 seconds, a status of another kind, a TLS error of its own side) is tried
again an hour later and said once per reason. An answer that fails a check of
section 14 is a state of its own too (`unusable`): said, not tried again until a
start, nothing changed. How the signer will bound a renewal beyond a revocation
is fundament's work, which has not landed; where that reason is read is
`verdict`. The state of the renewal is in memory only.

**`pledge vpn take FILE`** is the command line of `vpn.certificate`. It reads FILE, which has to be a regular
file of at most 16 KiB (else it ends with 3 and says so, and sends nothing), sends it as the command reads it, and
says what came back in the terms of the terminal. On standard output, one `name: value` to a line, as
`pledge status` does: `site`, `person`, `valid: from START until END`, one `identity` for each name of the
certificate, in its order, `profile: written` with `opened` and `trusted` (`yes` or `no`) or `profile: not written`.
On standard error, each line after `pledge: `, the words `pledge serve` tells the person (the profile waits in
System Settings and how to install it, and where the root is not trusted yet, that `pledge vpn profile` asks again),
or, where no profile is written, that profiles are written on a Mac only. It ends with 0 where the certificate was
taken, also where the profile is not opened or its root not trusted: the lines say so, and `pledge vpn profile` goes
on from there. A refusal ends with 4 and says in words which check the file failed and that nothing was changed
(`no-vpn`, `bad-vpn-key`, `other-site`, `other-person`, `not-newer`, `bad-vpn-certificate`, `unavailable`,
`bad-arguments`; the terminal of `pledge serve` names the check); no answer from `pledge serve` ends with 3.
Like every command but `serve` it takes `--state-dir` and `--socket-dir`.

**`pledge vpn profile`** is the command `vpn.profile` of `control.sock`: it hands
the profile of the site to the system as the command that takes a certificate
does (the trust for the IPsec policy where it is not given, then `open`, and the
same words) and, once `open` lists it, ends what status says of a renewed
profile that waits. `no-vpn` where pledge holds no VPN of a bundle, `no-profile`
where it has written no profile (no certificate yet, or no Mac).

**The VPN profile (on a Mac).** After a certificate is taken pledge serve writes
`vpn/<site>.mobileconfig`, 0600, atomically and synced, replaced whole at each
write (`src/vpn_profile.rs`, `src/pkcs12.rs`; ADR `vpn-profiles-on-a-mac`,
"The profile (P4)"): an unsigned property list with the profile, the identity as
a PKCS#12 payload and one IKEv2 payload per identity of the certificate, in its
order, whose `LocalIdentifier` is the identity, with new UUIDs at each write.
Each payload names its key exchange (record `vpn-key-exchange-hybrid-post-quantum`, proposed): in the IKE SA's
and the child SAs' parameters `AES-256-GCM`, `SHA2-256`, group 31 (X25519) and a lifetime of 1440 minutes, no
other proposal. Only where the bundle's `vpn.key_exchange` is `hybrid` and the Mac's macOS is 26 or later
(`sw_vers -productVersion`) the IKE SA's parameters also hold `PostQuantumKeyExchangeMethods` `[36]` (ML-KEM-768)
and the payload `AllowPostQuantumKeyExchangeFallback` `0`; the child SAs name none, for the IKE SA's covers them.
Where the bundle says `hybrid` and the Mac is older or its version cannot be read, the profile is the classical
one and the words of `vpn take` say why. A profile written before this change stays as it is until the next
certificate pledge takes writes another.
The PKCS#12 holds the VPN key (read from `vpn/key.pk8`, with its mode checked as
every read of it) and the person's certificate, with the intermediate beside
them; both bags are `pbeWithSHAAnd3-KeyTripleDES-CBC`, the MAC SHA-1, 2048
iterations. Its password is 32 characters of `[A-Za-z0-9]` from the system's
random source, new at each write, written in the file and nowhere else, never
printed, kept in no other file, and not in the record. The 3DES is `src/des.rs`:
no crate that makes this form is in the workspace's lock file; it is held to the
published block vector and to `openssl enc` and `openssl pkcs12` in its tests.

Then pledge hands the profile over, with no lock held, since the first step asks
the person: it writes the broker's `tls_root` to `vpn/tls-root.pem` and asks
`/usr/bin/security verify-cert -c <that file> -l -p IPSec -q`; where the root is
not trusted for the IPsec policy it runs `/usr/bin/security add-trusted-cert -r
trustRoot -p IPSec -k ~/Library/Keychains/login.keychain-db <that file>`, which
makes macOS ask the person, for at most five minutes. It trusts the root for
the IPsec policy and no other. Then `/usr/bin/open <the profile>`, which lists
it in System Settings. Programs run without a shell and with a time limit. A
step that fails does not undo the others: the words name what failed and why
(the trust is not given, or `open` did not list the profile and the file's
path is given to double-click), and the certificate and the profile stay.

`pledge status` shows `vpn`: the site, whether this machine writes profiles, the
start of the certificate pledge holds, and the profile last written (when, the
start of the certificate it was written for, its identities, whether it waits and,
where it waits, `old_ends`: the end of the certificate the installed profile was
written for, which is the time before which the renewed profile has to be
installed; a profile written before pledge kept it has none, and a profile that is
handed over has none either), read from
`vpn/profile.json` (its member `old_ends` is kept by the renewal, with `renewed`); as a line `vpn: <site>: profile written <time> for the
certificate from <start>: <identities>`, with a note where a later certificate
has no profile, and where the profile was written after a renewal and has not
been handed over since, that it waits for the person and that `pledge vpn
profile` opens it. A second line says how the renewal stands (the member `cause` is its code, section 7): when it is due and
when the certificate ends, or that the signer refuses it (enrol again), that its
answer is not a certificate pledge takes, that it is being tried again with the
reason, or that the certificate has ended. There is no line for a pledge set up
without a VPN.

*Not verified.* No Mac ran any of this. The property list, the PKCS#12 and the
order of what is written are checked here, the PKCS#12 by `openssl` (strict mode
`PLEDGE_REQUIRE_OPENSSL=1`, which makes a missing `openssl` a failure and not a
skipped test) and the property list by an XML parser; the three programs of the
Mac are run against a stand-in that logs the calls. The hand checks of the ADR
that this piece's code is for: M6 (that a renewed certificate over the same key needs the new profile at all,
or macOS takes it beside the key: pledge writes the profile after each renewal
whatever the answer; and that the renewal's mutual TLS sign-in is accepted by
the site's step-ca, which only a site with a signer shows), M1 (that `open` lists the profile, where in System
Settings, which the words name as the places of macOS 13 to 15 by Apple's
documentation; that the PKCS#12 with this password and a PKCS#8 key from ring
installs), M2 and M5 (the services, the replaced profile), M3 (that the flags of
`security` above do what the ADR says: `verify-cert` exits non-zero for a root
not trusted for IPsec, `add-trusted-cert` with `-p IPSec` leaves every other
policy alone, and the server is refused before and trusted after), M4, M7 and
M8 (the keychain's copy). The policy's name `IPSec`, which `security` compares
byte for byte, and `-l`, without which `verify-cert` fails a CA's certificate,
are read in Apple's published source of `security` and its manual page.

**`pledge status`** (`--format json`) asks nobody and shows no secret: person,
site (known only from a site bundle), the broker and whether pledge is signed
in, since when, and the last failure as one of `unreachable`, `tls`,
`signin-refused`, `signin-blocked`, `superseded`, `silent`, `protocol`, `lost`
(since the start of `pledge serve`); the four purposes with fingerprint and,
for `confirmed` and `automatic`, whether a certificate the broker sent verifies
now for the key there is; the services pledge knows from their entries, each
with host, name, URL, `at`, until when the host's certificate is good or that it
lapsed, and whether `hosts` has another key for the host; the notice about the
release the site pins; the path of the SSH agent socket (`agent_socket`); the
number of delegations; version, release and commit of the running pledge. The services come page by page (`services.list`), since
all of them may not fit one line of the socket, and so do the delegations of `pledge agents list` (`agents.list`, each page
below the line by its size in bytes); the command still shows one list.

**`pledge --version`** names the version, the release's tag if it was built as
one (`PLEDGE_RELEASE`, which `ci/package/package.sh` sets), else that it is no
release, and the commit.

## 8. Platforms

The first version of pledge with hardware keys is macOS: Secure Enclave
(P-256), user presence (Touch ID or the login password) as the presence
check, programs identified by code
signature, native dialogs. That part is Swift, as separate programs: a key
holder in an app-like bundle with a Developer ID provisioning profile, run
twice as a `launchd` service (one process for the keys with a presence check,
one for those without, ADR `mac-process-split`), and a dialog program that
`pledge serve` starts, which holds no key and decides nothing. The holder
keeps its items in the data protection keychain under an access group of its
own, which a program reaches only if the owner's developer identity signed it
with that group and a profile that authorizes it (ADR
`mac-holder-binds-each-request-to-pledge`); every key is "after first unlock,
this device only" (ADR `mac-keys-after-first-unlock`).

For development and for stage 1 of the approval system, pledge runs on Linux
and macOS with keys in files, dialogs on a terminal, and programs identified
by path. That form protects nothing and says so when it starts.

**What `config.json` chooses.** Which key holder and which dialogs
`pledge serve` uses is what `config.json` says, as it was read at the start:
never a request, an argument of a client or a variable of the environment.

Without `key_holder` and `key_holder_service` the keys are in files, held by
`pledge key-holder`, and a presence check is a question on the terminal.

| Member | With it |
|---|---|
| `key_holder` | that program, started twice (section 7), speaking [`doc/holder-protocol.md`](doc/holder-protocol.md) over a socket to a child and saying that it asks |
| `key_holder_service` | a Mac only: the identifier of the Mac holder, whose two services pledge connects to (below); no program is started for a holder |
| `dialog` | the questions are asked in that program's window ([`doc/dialog-protocol.md`](doc/dialog-protocol.md)) and not on the terminal; it needs `key_holder` or `key_holder_service`, since the window cannot approve and a touch of the holder's is the yes |

- `key_holder_service` is a code signing identifier: letters, digits, dots and
  hyphens. With `key_holder` as well, or on Linux, the start stops.
- `key_holder` and `dialog` are each an absolute path, never looked up on a
  search path or beside
  pledge. After its links are resolved the program is a regular file that can
  be run, owned by root and not writable by group or others, and so is every
  directory above it: the rule for `ssh-keygen` (section 3). So a program of
  the person's account can neither change what is started nor name one of its
  own making.
- **What is named and cannot be used stops the start**: a program that is
  missing or not trusted, a holder that does not start or cannot be reached,
  speaks another version or says that it asks nothing. pledge then serves
  nothing and never
  falls back to keys in files. A dialog program is looked at when pledge
  starts and started at the first request; if it cannot be started then, the
  request is refused (section 4, step 6).
- The programs `config.json` names are started without arguments and with an
  empty environment.
- With a holder and no `dialog` the dialogs stay on the terminal, for the
  owner (ADR `mac-process-split`).
- `config.json` is the person's file. In a build from the checkout, a program
  that can write it can take these members out, and pledge then starts with
  keys in files, has none of the keys in the key holder, and says so at its
  start; it cannot make pledge start a program of its own, nor take a service
  that does not satisfy pledge's requirement, which names pledge's own team.
  **The pledge of a release's package has the form fixed in its build** (below).

**The Mac holder's service** (ADR `mac-holder-binds-each-request-to-pledge`,
"pledge's side"). With `key_holder_service` `pledge serve` connects to
`<identifier>.asking` and `<identifier>.automatic`; `launchd` starts the
program at the first message.

- At its start pledge reads its own team from its own signature. A pledge
  without a team stops with `key_holder_service needs a pledge signed by a
  team`.
- On each of the two connections it sets, before anything is sent, the
  requirement `anchor apple generic and certificate
  leaf[field.1.2.840.113635.100.6.1.13] exists and certificate
  leaf[subject.OU] = "<its own team>" and identifier "<holder identifier>"`.
  So a service of the same name that another program of the account put there
  is never taken for the holder. XPC checks what a side receives: the version
  request, which carries nothing but the version, reaches such a service; its
  reply is dropped and the start stops with `the key holder does not satisfy
  its requirement`.
- It sends version 1 on each and takes the reply within 10 seconds; the
  holder must say that it asks.
- Without the service (not installed, or pledge not in a session logged in at
  the Mac, for example over `ssh`) pledge names it, says `the key holder
  service is not there: it comes with the package, and is reached only from a
  session logged in at the Mac`, and does not start.
- A holder that ends while pledge runs is a holder that died
  ([`doc/holder-protocol.md`](doc/holder-protocol.md) section 7): the pending
  call fails, pledge does not connect again, and every later call fails until
  `pledge serve` is started again.

**The package's form** (the operator's decision of 2026-12-02). A `pledge` that
`ci/package/package.sh` built for a release on a Mac has the holder's identifier
(`de.c-it-work.procession.pledge.holder`) and the dialog program's path
(`/usr/local/libexec/pledge/pledge-dialog`) built in (`build.rs`:
`PLEDGE_PACKAGE_HOLDER_ID` and `PLEDGE_PACKAGE_DIALOG`, both or neither, for a
macOS target only; `src/package_form.rs`). It always uses the holder's two
services and the dialog program, and does not start without them: the start
stops as it does for a named holder or dialog that cannot be used (above), and
never falls back to keys in files. `config.json` cannot turn that off or name
another: `key_holder` in it, another `key_holder_service` or another `dialog`
stops the start and names the member; the built-in value may stand there and
changes nothing. The start says that the holder is the one built into the
release. A build from the checkout, a build without a release and any other
system have neither value, and `config.json` keeps the choice there. The
package puts the programs there and loads the services
([`doc/mvp-install.md`](../../doc/mvp-install.md), "What the package
installs"), among them `pledge serve` itself, a launch agent of the person's
graphical session (label `de.c-it-work.procession.pledge.serve`, in
`/Library/LaunchAgents`): `/usr/local/bin/pledge serve` with no options, so with
the default state and socket directories, started at the load, after the
holder's two services, and started again by `launchd` ten seconds after it
ended by anything but a successful exit. Nothing it prints is kept. With the
window for the questions (above), it needs no terminal. The unsigned archive's `pledge` has the form too, and has no team,
so it does not start: the archive is what `sign-mac.sh` signs.

**Who the key holder answers** (the same ADR). Only pledge, with no list that
grows and no way to add to it: another program is to reach a key only through
pledge's sockets. XPC delivers the Mac holder only messages whose sender
satisfies its requirement on pledge: a Developer ID Application certificate
of the holder's team, pledge's identifier (built into the holder,
`CALLER_ID`), and none of the entitlements that let code in; and the holder
refuses a connection of another user. The requirement has no term for the
hardened runtime, and by the operator's rule on notarization it does not ask
for a notarized pledge: a pledge the team signed without the hardened runtime
is answered. pledge is signed with it, and `ci/package/sign-mac.sh` refuses a
pledge without it. The holder in files and the fake keep the socket pledge
hands its child ([`doc/holder-protocol.md`](doc/holder-protocol.md) section 2)
and check no caller.

**Built, and shown on a Mac at one commit.** pledge's side is built: the
requirement, the connections, the frames, the end and the words above are
tested on Linux against a model of libxpc, and the calls into libxpc and
Security.framework (`src/holder_xpc.rs`) are type-checked there for a Mac.
The operator's hand test, piece 8 of the ADR's "The pieces to build, in
order" (`mac/hand-test/run.sh`: the first signed run of
[`doc/holder-for-a-mac.md`](doc/holder-for-a-mac.md), then
[`doc/first-approval-on-a-mac.md`](doc/first-approval-on-a-mac.md)), is
recorded:

- **Property**: the holder answers only a caller signed as pledge, also
  across `exec` (step E of the first signed run), and an approval with the
  confirmed key verifies (step 30 of the first approval).
- **Date and commit**: 2026-12-06, 23:25 UTC; procession `b7d8467`.
- **Environment**: the operator's Mac, macOS 27.2.1 (26B131), a terminal of
  the logged-in session; a Developer ID Application certificate of the team;
  pledge under an identifier of its own, with its own App ID and Developer ID
  profile.
- **Result**: shown. The run ended with six differences, none in those
  steps. Four were faults of the script and its pages, corrected there: an
  exact time at step 21 (`after 3.2 s` where `3.0` stood), the form in which
  `security` prints a label (step 39), and an empty answer at step 19 of the
  first approval and at the closing question, which the script counted as
  differences. At step K a holder ran that no connection it served had
  started; the ADR's rule that a refusal does not end the holder allows it,
  and what started it is to see. At step 28 a dialog came while `security`
  found no item; its text is not in the record. `codesign` asked for no
  password, and the undo left nothing.

The record holds for `b7d8467`, as every run of the page does: a later
change to the holder (`mac/src`) or to pledge's side of it needs the run
again. That this check is shown is the condition this paragraph set for
raising an automatic ceiling on its strength; whether one is raised is not
decided here. The package's form is tested on Linux (`src/package_form.rs`,
`mac_form_tests.rs`: the built-in values, what `config.json` cannot do, the
start that stops on a dialog that is not there); that a build for a Mac with
`PLEDGE_PACKAGE_HOLDER_ID` set has them, and what the installed package does,
is not shown: the run named the holder in `config.json`. How far the holder's
side is built, [`doc/holder-for-a-mac.md`](doc/holder-for-a-mac.md) says.

On a Linux server p-reserve logs in with a key file and pledge is not
involved.

## 9. Relation to p-reserve

- p-reserve reaches its repository over pledge's XPC service
  `de.c-it-work.procession.pledge.bound`, whose listener requires p-reserve's
  code signature on each message, and pledge offers it its bound key there,
  for the login to the repository server only; on a release's pledge
  `agent.sock` offers that key to nobody (ADR
  `preserves-bound-key-only-over-xpc` in `doc/adr/`). Both sides are built
  (section 3, rule 3; p-reserve's `SPEC.md`, "Platforms", for its relay);
  neither has run on a Mac.
- pledge makes p-reserve's bound key at its own setup and sends its public half
  to the site in the enrolment request (section 7). p-reserve's desktop app
  makes no key and shows no key line: it finds the key with `keys.list`, and
  where there is none says to set pledge up from a new invitation. The app is
  not built.
- p-reserve's part that takes snapshots runs as root, a helper reached over
  XPC by the signed preserve only (ADR `mac-snapshots-through-a-root-helper`
  of p-reserve); it reaches no socket of pledge.
- A Mac's backup target comes from the site bundle: pledge keeps its
  `backup` object and answers `backup.target` (ADR
  `a-mac-gets-its-backup-target-from-the-site-bundle`), to p-reserve's daemon
  and command line over the XPC service
  `de.c-it-work.procession.pledge.target` only (section 7). What p-reserve
  does with it is p-reserve's.

## 10. Order of work

1. The SSH agent protocol and the parsers (user authentication, SSHSIG,
   session binding, host keys), ported with Atticus's tests as the
   specification.
2. `pledge serve` with keys in files: the SSH agent socket, section 3, the
   record, dialogs on a terminal.
3. Approvals with keys in files: `service.sock`, section 4. This is stage 1
   of `doc/approvals.md`, with p-robe as the service.
4. Secure Enclave keys and Touch ID; who a program is, from its code
   signature.
5. p-reserve as a client with a bound key.
6. The connection to the broker: stage 2.
7. The desktop app.

## 11. Open, each with a proposal

- **The name.** `pledge` unless a better one turns up.
- **Which way keeps a key's handle on a Mac.** Section 8 says where (the
  keychain, readable only by pledge's signature). Of the two ways, a
  login-keychain item whose access list names pledge's signature or a
  permanent key under an access group, the owner decided on 2026-11-24,
  after the keychain hand checks, for the first (ADR
  `mac-key-handles-and-the-identity-on-the-same-mac`). Of step 4 the key
  holder is built ([`doc/holder-for-a-mac.md`](doc/holder-for-a-mac.md)), after
  the owner's Mac hand checks, the dialog program for a request, and that
  `pledge serve` starts both where `config.json` names them (section 8).
  Open of step 4: a native dialog for the questions with a yes among their
  answers (who a program is, from its code signature, is built and not shown on a
  Mac: section 3, "As built"); the release's identifiers and package for the two
  programs.
- Decided on 2026-11-18: two Mac apps, one for pledge and one for p-reserve,
  from one Swift code base; on 2026-12-08 that they are written new
  ([the ADR](../../doc/adr/mac-apps-written-new-without-atticus.md)).
- **The interfaces**: the three sockets, the record's format. After the
  call, request and approval of `doc/approvals.md`.

**Strings from outside.** Nothing that came from outside (a file another writer could have touched counts) is written
into JSON or text as it is. What a person is asked about is refused at entry; what is shown as data goes through the escape
form of `p-ermit` (visible, reversible, bounded): `pledge history`, the lists (text and JSON, an object with an escaped string
carries `"escaped": true`), the key comment on the SSH agent socket, the program path of a peer in the record (`escaped`,
`clipped` at 200 characters), and errors (never the offending value, except escaped and bounded). `programs.json` is validated
when read and refused whole if a name breaks the rule. ssh-keygen's stderr goes only to a log, escaped and bounded.

**Repeated keys.** JSON that is decided on, or that is pledge's own state read back, is read by `p_ermit::json`, which
refuses an object with a repeated key at any depth (never its first or its last value): a command on `control.sock`
(`malformed-line`, the connection closed), a message on `service.sock` (p-act's exchange reader, as for any malformed
line), `programs.json`, `answers.jsonl`, `delegations.json`, `services.json`, the record (a break, reported by `pledge history`; as for any
unreadable line), the keys' metadata (read as none). A damaged state file stops the start, as before.
