# Approvals - design

*Explanation.*

How a service learns that a person agrees to an action their agent asked for.
This document is about the whole system: several programs on several
machines. Six of them are programs of this workspace's crates:

| Program | Crate | Part |
|---|---|---|
| `pledge` | [`p-ledge`](../crates/p-ledge/SPEC.md) | the person's end |
| `page` | [`p-age`](../crates/p-age/SPEC.md) | the broker |
| `pact` | [`p-act`](../crates/p-act/doc/pact.md) | the agent's end: signs each call |
| `probe` | [`p-robe`](../crates/p-robe/SPEC.md) | a service: a host's diagnostics |
| `player` | [`p-layer`](../crates/p-layer/SPEC.md) | a service: places and tunes a host's processes |
| `porter` | [`p-orter`](../crates/p-orter/SPEC.md) | a service: compiled catalogues of rated commands |

Status: built in part. Stages 1 and 2 of section 8 are built, with the
persons' keys in files. Not built: of stage 2, keys in the Secure Enclave, the
presence check in hardware and the sandbox of R2; of stage 3, R10 at the
broker, the job that reads group memberships, and renewals of the certificates
the approvals CA issues; stage 4. What each program does today is in its own
specification.

This document fixes who does what and why. The formats are in
[`approval-formats.md`](approval-formats.md), the messages and connections in
[`approval-connections.md`](approval-connections.md). Section 7 proposes the
numbers; section 10 lists what is decided and what is open.

## 1. Terms

Each word below means one thing in this document and in the crates'
specifications. Where everyday use has a second meaning, the table says which
word stands for that instead.

**Who and what**

| Term | Meaning |
|---|---|
| person | a human with a row in the site project. The person's name there is the login of their Unix account on every host of the site ([`approval-formats.md`](approval-formats.md), section 2) |
| administrator | a person who maintains the site project and may block others at the broker |
| agent | an AI program a person started to act for them. Never the SSH agent: that is always written "SSH agent" |
| sandbox | where an agent runs. It gives the agent no account, no shell and no key of its person; the agent's only way to the outside is calling services |
| service | a program that can carry actions out and offers them to agents. Never a job of the operating system: that is "a job of launchd" or "a unit" |
| host | a machine a service runs on |
| target | what an action acts on: a host, a disk, a unit, a path |
| pledge | the program on the person's machine that holds their keys, asks them and signs. "The person's machine" is the machine it runs on |
| broker | the one central program of a site (`page`): it checks that a request may be put to a person, carries it there and back, registers delegations |
| site project | the fundament site repository: the source of truth for persons, groups, hosts and rules. On a site with a directory, who is in which group is the directory's |
| approvals CA | the key that certifies persons' keys and the broker's |
| issuer | whoever holds the approvals CA's key and signs with it. Never the broker |

**What is said and signed**

| Term | Meaning |
|---|---|
| action | one named operation of a service, with its parameters. p-robe calls its actions verbs |
| call | an agent's signed statement: this service, this action with these parameters, under this identifier, until then |
| request | a service's signed statement of one action it was called to carry out: the call and its rating. Never a message on the SSH agent socket: that is a "signing request" |
| deadline | the moment after which a call, and the request made from it, is void: nobody may approve it, and nothing is started for it. The agent sets it in the call; there is no other time in the exchange |
| approval | pledge's signature over a request. `confirmed` if the person was asked, `automatic` if not |
| clearance | the broker's signature saying a request passed its checks |
| delegation | the certificate pledge issues for an agent's key when the person starts the agent, together with the two ceilings and the services it is for, which stay in pledge |
| grant | fundament's rule that a group may run named commands on hosts of named classes. Nothing else is called a grant |

**How bad, and what follows**

| Term | Meaning |
|---|---|
| exposure | the most sensitive data an action can return, at worst: `open`, `internal` or `secret` |
| damage | the worst an action can do to what exists: `none`, `recoverable` or `lasting` |
| disruption | how much an action can disturb what is running, at worst: `none`, `brief` or `outage` |
| rating | exposure, damage and disruption together, stated by the service for the concrete parameters, always as the worst case |
| ceiling | a rating in a delegation. Up to the automatic ceiling a request is signed without asking; above it and up to the ask ceiling the person is asked; above that it is refused |
| mode | what pledge does with one request: `refuse`, `ask` or `automatic`. It follows from rating and ceilings |

**Saying yes and no**

| Term | Meaning |
|---|---|
| ask | show the person a dialog |
| presence check | the key hardware requiring the person for one signature: on a Mac Touch ID or the login password (user presence; the owner's decision, since a key that takes a finger only cannot sign on a docked Mac without a sensor) |
| decline | the person says no in a dialog |
| refuse | a program says no without asking the person |
| withdraw | end a delegation before its time, by its person or an administrator |
| block | an administrator stops a person or one of their keys at the broker; or a person stops a local program in pledge |
| retire | a person ends one of their own keys |

Not used at all: "authority", "relay", "role", "kind", "shell" for a desktop
app, "revoke", "confirm" as a verb.

## 2. What it is for

- **U1** An agent wants a service to carry out an action. The person approves
  that one action on their own machine.
- **U2** An agent has actions carried out whose rating its delegation makes
  automatic. The person's machine signs them without asking and records them.
- **U3** A person withdraws a delegation; the agent can do nothing more.
- **U4** A person's machine is lost. An administrator blocks its keys and
  enters new ones in the site project.
- **U5** The person's machine or the broker cannot be reached. Nothing is
  carried out.
- **U6** Where no service offers what is needed, an agent asks for one
  command to be run on one host. The person sees the command exactly as it
  will run and approves that one execution.

Not a use case, now or later: **a login or a session for an agent.** A login
is as broad as the account it opens, and a session takes whatever is typed
into it. An agent gets actions.

Later (section 9): requests between persons, a second person's approval, an
agent proposing or extending its delegation.

## 3. Rules

**R1. Nothing is carried out for an agent without an approval from its
person's own machine.** No other party can release an action: not the
broker, not an administrator, not the agent.

**R2. An agent runs in a sandbox.** It has no account on any host, no shell,
no key of its person and no sudo rule. Services are its only way to act.
Whatever a person can do under their own login on a host (the dispatcher of
p-robe by sudo, for one) is not reachable from the sandbox. Without this
rule R1 means nothing: an agent that runs as its person needs nobody's
approval.

From stage 2 on, a sandbox runs the signer (`pact`, section 10) under an
account or in a container of its own: the model reaches it only through
`pact`'s interface and can read neither the key nor the bundle. That is a
requirement on how a sandbox is built (what `pact` must be given is in
`crates/p-act/doc/pact-in-a-sandbox.md`); how it is built is a proposal of its own
when stage 2's sandbox is taken up. In stage 1 the model and `pact` may run
as one user in one sandbox. What that leaves open: the model can read the
agent's key, so it can sign calls itself, past `pact`'s list of tools, and
carry the key out. Every call still needs an approval from the person's
machine and is recorded there, and the key ends with the delegation; what
is exposed is everything in mode automatic, from wherever the service can
be reached, until the delegation ends or is withdrawn.

**What an action returns may contain text that is not the service's.** A
diagnostics action returns text from the host, and some of it was chosen by
whoever runs processes there or wrote a file that is read: a thread's name,
a command line, a file's bytes. It reaches the agent's model as data, and a
model may be led by it. Escaping what does not display as written (which
the service does to everything it passes on) is not the protection, and
nothing fully is. What bounds the damage is what bounds an agent anyway: R1
(nothing happens without an approval from the person's machine, and the
person sees the call, not the agent's reasons), R3 (never more than the
person), the sandbox (the agent reaches services and nothing else), and the
record. What is exposed is what a misled agent can do without a person:
calls in mode automatic, and what it tells its person. A service returns
results as structured content with named fields, never as prose it
composed, and says of each action whether its result can carry such text;
that is a courtesy to an honest model and a handle for a person, not a
control. One place remains where a service addresses a model in words of its
own: the description of each of its actions in the catalogue, one line of at
most 600 characters under the character rule (an action whose description
fails is dropped, never cut). Those are the service's words; a service that
is taken over can lie in them as it can in its results, and what bounds the
damage is the same. The sentence that says an action's result can carry
text from the host is not among them: the signer adds it itself, in the
same words for every service.

**R3. An agent may have carried out at most what its person may.** A
delegation names some of the person's groups and can only narrow. Nobody but
the person can issue one, and it cannot be passed on.

**R4. The rating and the ceilings decide whether the person is asked.**

Whether an action reads or writes says too little. Reading a process's
memory changes nothing and can reveal everything; deleting a build directory
destroys data that nobody misses; a measurement that loads a realtime host
reveals and destroys nothing and can still stop what runs there. So a
service rates each request on three scales, and rates the worst that can
happen:

| Exposure | The answer can contain, at worst | Examples |
|---|---|---|
| `open` | what any account on that host may see | load, uptime, the list of units |
| `internal` | how the host or the site is set up and what runs on it | configuration, logs, process arguments |
| `secret` | other people's data, credentials, memory contents | `/proc/<pid>/mem`, a home directory, a key file |

| Damage | The action can, at worst | Examples |
|---|---|---|
| `none` | change nothing | every pure query |
| `recoverable` | change or remove what can be brought back or rebuilt | clear a cache or a build directory |
| `lasting` | lose data or state for good | format a disk, delete a dataset |

| Disruption | What is running can, at worst | Examples |
|---|---|---|
| `none` | not notice | every pure query that costs little |
| `brief` | be slower, or interrupted for seconds | a measurement that loads the host, a restart of a unit that comes back |
| `outage` | be down until someone acts | stop a unit, take an interface down |

- **Rating is the service's responsibility.** It knows its actions; nobody
  else does. It rates the request with its parameters (which path is read,
  which directory is cleared), and what it cannot tell it rates at the top.
  Where a call may be rated lower than its action's worst case, the rule for
  that is data beside the action, not code: for a path, a list of prefixes,
  matched after the path is resolved. The rating is made again where the
  action is carried out, on the object as opened there, and the action is
  refused if that rating is higher than the one approved. Nothing is rated
  lower under a directory that anyone but its owner or root can write to:
  such a call keeps the action's worst rating.
- A command (U6) is always at the top of all three.

A delegation carries two ceilings, each a rating:

| Ceiling | Proposed default | Highest a person can set |
|---|---|---|
| automatic | `open`, `none`, `none` | `internal`, `recoverable`, `brief` |
| ask | `secret`, `lasting`, `outage` | `secret`, `lasting`, `outage` |

A request at or below the automatic ceiling on every scale is `automatic`;
otherwise, at or below the ask ceiling on every scale, `ask`; otherwise
`refuse`. The top of any scale is never automatic: a service accepts an
automatic approval only for a request rated below `secret`, below `lasting`
and below `outage`.

The scales are independent. A person who lets an agent clear build
directories unasked (damage up to `recoverable`) has not thereby let it load
a host.

**R5. A call is good for one request.** A call names the service, the action
and its parameters, and carries an identifier (random, 128 bits, a UUID) and
a deadline; all of it is under the agent's signature. pledge decides on a
call's identifier once: as soon as it approved, or the person declined, the
identifier is used, and stays so until the deadline, after which the call is
void anyway. The same request again gets the same answer again, the same
approval, not a second one; a different request under a used identifier is
refused. A declined call is not put to the person again: an agent that
wants to try again makes a new call.

**R6. A request cannot say something else than the call.** A request
contains the call as the bytes the agent signed and adds only the rating;
action, parameters and deadline exist once, in the call. What pledge
compares is that the service that signed the request is the service the call
names. A request from any other is refused and recorded.

**R7. A call has a deadline, and an approval covers that one request, once,
until then.** The agent sets the deadline: how long it is prepared to wait.
There is no second time in the exchange. When the deadline passes without an
approval, the service answers the agent's call with "expired", and pledge
records the request as expired. An approval that arrives late is worthless:
the service refuses it. The deadline bounds the start of an action, not its
run time.

**R8. Only a person's own agents reach that person.** A request reaches a
dialog, or an automatic approval, only if its call is signed by an agent
whose delegation this pledge issued, not past its end and not withdrawn,
and only for a service that delegation is for: the hosts and service names
the person gave when issuing it. Everything else is refused without a
dialog.

**R9. pledge signs only what it shows, and shows it as it is.** A dialog is
built from the request's fields and nothing else. No field is shortened or
altered for display: a request with a field that is too long, or that
contains control characters, bidirectional marks or line or paragraph separators, is refused. What the
agent says about its reasons is shown as the agent's claim, apart from the
rest.

**R10. What a person may have carried out is the site's answer**, not a
second rule set. The person is enabled (`persons.yml`, `enabled`); every
group the delegation names is a group the person is in at that moment; and
at least one of them is among the groups that the service's binding names
for this host. That is the whole test: the groups in a certificate are what
the person chose when issuing it, and a delegation can only narrow what the
person has, which the broker enforces by the "every": a delegation that
names a group the person is not in is refused whole, so that a service which
grants by the certificate's groups (as `place` does) may believe them once
the clearance verifies. Someone removed from a group loses it for agents
that are already running, and their pledge must issue new delegations
without that group; a group that is an entitlement passes
like any other. Each fact is read where the site keeps it: persons, hosts
and service bindings in the site project; who is in which group in the site
project on a local site and in the directory on a directory site. Where a
group is admitted to log in (`access`) plays no part: an agent does not log
in. Commands (U6) are a separate, later rule over grants. The broker
evaluates it.

**R11. When in doubt, no.** Expired, unreachable, unverifiable, unknown: no
action.

**R12. Everything is recorded on the person's machine**: each request that
reached it, the answer, the key that signed, the agent. The answer is one
of six: approved, declined, refused, expired, cancelled (the service gave up
before there was an answer) or lost (pledge stopped while the request
waited). A request that waits for the person is recorded when it arrives,
before any dialog, so that "each request that reached it" holds even if
pledge dies. `approved` means that this machine signed, not that the action
was done: what a service then ran is in the service's own log, which carries
the call's identifier.

## 4. Threat model

### What is trusted, and for what

| Trusted | For | Not for |
|---|---|---|
| a service | doing what its request says and nothing else; rating honestly. A service can do what it can do, with or without a request, so nothing here can restrain it. Where the action runs (p-robe's dispatcher) the rating, `host_text`, the deadline and the call's identifier are checked against what was approved, and concrete paths are rated again; that the action and its parameters equal the approved ones is not checked there, because the dispatcher neither holds nor verifies the request. The service's account can therefore run any action within what the dispatcher admits, and taking over that account is taking over the service. Closing that would mean handing the dispatcher the request and the approval to verify itself: a design of its own, not now | |
| the site project, the directory on a site that has one, and their administrators | saying who is who, who is in which group and who may what; entering people's keys | |
| the broker | keeping what a person may not have carried out away from them (R10); honouring withdrawals and blocks; limits; being there | releasing an action (R1); saying who a person is; saying a request is a person's own agent's (R8, which pledge checks itself) |
| the sandbox | giving an agent no way out except services (R2) | keeping the agent's key secret |
| the key hardware of a person's machine | not giving up a key; a presence check where the key demands one | |
| OpenSSH's signature tools | verifying correctly | |

Not trusted at all: agents, and the network.

The broker is trusted for a lot. What it cannot do, even taken over, is have
an action carried out that the person's machine did not sign, or put a
request in front of a person that is not from that person's agent.

### What must hold

| # | Goal |
|---|---|
| G1 | An agent does no damage by mistake or by being talked into it |
| G2 | An agent cannot be used by someone else |
| G3 | A person does no damage by mistake, and nothing beyond their rights |
| G4 | A stranger gets no access and can approve nothing |
| G5 | No person can act as another |
| G6 | Nobody can put requests in front of a person except that person's own agents |

### Threats

| Threat | Goal | What stops it | What remains |
|---|---|---|---|
| An agent asks for something harmful (a bug, an injected instruction) | G1 | R2: it can only ask. R3: only inside its delegation. R4: anything at the top of a scale needs the person; by default so does everything but a harmless query. Limits on how much it may ask (section 7) | A harmful action under a ceiling the person raised. A person who approves a plausible request. A service that rated too low |
| An agent's key is copied (the sandbox's host, a leak) | G2 | The key is short-lived and narrow: pledge approves under it only for the services it was issued for (R8). R1: every use passes the person's machine and is recorded there. The person withdraws the delegation in pledge, which stops signing for it at once. That it reached pledge, the person has only from the front end; an administrator's withdrawal at the broker does not pass through the person's account (section 5, "Withdrawing") | Until someone notices: whatever lies under the automatic ceiling, at the services it was issued for. By default harmless queries. Where a program of the person's account answers in pledge's place and swallows the withdrawal, the delegation lives to its end, within what it was issued for, unless an administrator stops it at the broker. Where the sandbox does not keep the signer apart from what the model runs (R2), the model's own code can be the one that copies it |
| A call is captured and sent again | G1, G6 | R5: one request per call, enforced by pledge | Nothing known |
| A request says something else than the call | G1 | R6 | Nothing known; the service is trusted anyway |
| The sandbox leaks: the agent gets its person's account | G1 | Nothing in this design (trusted, above) | Everything the person can do on that host. R1 does not apply any more |
| A person approves the wrong thing, or asks for more than they may | G3 | R10 at the broker. R9: the dialog shows the request as it is | An entitled person approving a wrong but permitted action. A second person's approval is later |
| A stranger sends calls, requests or approvals | G4, G6 | An approval verifies only with a key the approvals CA certified for that person. R8 keeps requests away. A request verifies only with a service key that a known host certified. The broker is recognised by its certificate | Nothing known |
| A person's machine is stolen | G4 | A confirmed approval and a new delegation need a presence check. An administrator blocks its keys at the broker; no clearance, no action | Until it is blocked: automatic approvals for agents already running. On a Mac the automatic key is usable after the first unlock since boot, so a locked screen does not stop them; what bounds them is the delegation's end and the administrator's block. |
| A person signs as another | G5 | Each key is certified for one person by the approvals CA; a service checks that the approval is by the person the request names; an administrator, not the person, enters keys | An administrator entering a wrong key (trusted) |
| Someone floods a person with dialogs | G6 | R8, checked by pledge itself; limits and muting (section 7), enforced by pledge; one dialog at a time | A person's own agent, up to those limits |
| The broker is taken over | G3 | R1, R6, R8 are checked by pledge and by services without it | R10 is gone: a person can have carried out what the site would not let them. Withdrawals by an administrator and blocks are gone. It can refuse everything, and sees who asks for what |
| The broker is taken over and a person's machine is stolen | G4 | The presence check for confirmed approvals | Automatic approvals, until that person's certificates run out |
| Someone on the network | all | TLS; everything that matters is signed; calls and requests are single-use and end | Delay and loss, which end in "no" |
| A local user of a host plants text in what an action returns (a process's name, a file) | G2 | R1, R3, the sandbox, the record: a misled agent still needs the person for everything not automatic | Calls in mode automatic that the agent makes because it was misled; what the agent tells its person |
| Malware in the person's session | G4 | Presence checks; pledge checks which program connects to its sockets | Automatic approvals. A dialog imitated to obtain a touch or the login password. With keys kept as blobs in files (stage 2 on a Mac) such a program can use the keys that have no presence check (the bound key, the automatic approval key, the connection key) itself, without pledge, its rules or its record: observed on a Mac, where another program signed with the key files and with a copy of them, and a copy still signed after the file was deleted. What bounds it is the automatic ceiling, the broker's checks and blocks, and the service's log; pledge's record shows nothing of it. It can also raise a Touch ID prompt for the confirmed key under its own name (`crates/p-ledge/SPEC.md`, section 11). It can answer pledge's command line and app in pledge's place: they then show false state, and a block, a withdrawal or a retirement is reported done while pledge never gets it (`crates/p-ledge/SPEC.md`, section 7, "Who answers on `control.sock`") |
| A service lies about what it will do, or rates dishonestly | G1, G3 | Nothing (trusted) | Stated so that nobody assumes otherwise |

## 5. By what means

**Signatures.** SSHSIG, one namespace per use (call, request, approval,
clearance, connection), verified with `ssh-keygen -Y verify`. A service
needs no library. Every signature is verified with `ssh-keygen -Y verify`;
not every one is made by `ssh-keygen`. An agent's call, and everything pledge
signs, are produced without it: the signer in the sandbox must never have
its key as a file, and a person's keys are in key hardware, where
`ssh-keygen` cannot reach them. All of these are written by one writer of
the form, in `p-act`, which is handed the signer; it is tested against
`ssh-keygen` byte for byte where the algorithm allows and by verification
where it does not.

**A person's keys**, made in the machine's key hardware. pledge prints their
public parts as one block; an administrator enters it in the site project.
What the administrator relies on there: a setup or a passed-on key is as safe
as the person's account at that moment, since a program of that account can put
keys of its own in their place, and neither the one-time code's tag nor a
comparison in person shows it
(`crates/p-ledge/SPEC.md`, section 7, "Who answers on `control.sock`").

| Key | Presence check | Signs |
|---|---|---|
| confirmed approval | each signature | approvals the person was asked for |
| automatic approval | none | approvals in mode `automatic` |
| delegation | each signature | an agent's certificate |
| connection | none | pledge's sign-in to the broker |

The keys an SSH client logs in with are separate again (p-ledge's
specification).

**Certificates for persons.** The approvals CA certifies the two approval keys
for their person and use (`<person>:confirmed`, `<person>:automatic`). A
service holds one line, the approvals CA's key, and tells a confirmed approval
from an automatic one by the name it verifies against. A certificate is
valid for 90 days and renewed at a converge while the person is enabled in
the site project (section 7). The approvals CA's key is the issuer's (section 6), never at
the broker: a broker that could certify keys could approve as anyone.

**A service has a key of its own, certified by its host.** The host's SSH
host key signs a certificate for the service's key, naming the service. The
service signs its requests with its own key and needs no access to the host
key, so it does not have to run as root for that. Whoever verifies a request
needs the host's public key, which the site already knows for every host and
which pledge already uses to verify hosts for logins. The certificate is
issued when the service is installed, by whoever may read the host key (the
site's provisioning, as root), and is renewed on the host by a root timer,
without a converge (section 7). A host that
is taken over has lost its services anyway, so this adds no new trust.

**The broker has a certificate too.** The approvals CA certifies the broker's key
under the name `broker`, which no person can have. With that key the broker
signs its clearances and everything it sends to a pledge (blocks,
withdrawals, renewed certificates, group names), and pledge and services
accept nothing as the broker's that it does not verify. The connections to
the broker are TLS with a certificate from the site's own certificate
authority; every site has one (section 10). A service and a pledge
therefore hold two things, each for one purpose. The approvals CA's key is the
anchor for who signed what; nothing that matters rests on anything else.
The TLS root says only that a connection reaches the broker or a service: it protects against delay, loss and listening, not against
forgery.

**The call.** What an agent signs, with its delegated key: the host and name
of the service, the action and its parameters, an identifier (random, 128
bits), and the deadline. The service puts the call into its request
unchanged, as the bytes it received. The exact formats are in
[`approval-formats.md`](approval-formats.md).

**Delegation.** pledge creates the agent's key pair, signs the public part
into an SSH certificate with the person's delegation key (validity; the
person as its only principal; the chosen groups in the extension
`groups@procession`), registers the certificate with the broker, and
gives key and certificate to the sandbox as the person starts the agent. An
SSH certificate cannot be the issuer of another, so a service cannot verify
that chain with `ssh-keygen`; it does not have to (R1). pledge checks calls
against the delegations it issued. The broker checks them against the
person's delegation key from the site project.

**Who checks what.** Each check is made by the party that loses if it is
skipped.

| Check | Service | Broker | pledge |
|---|---|---|---|
| the call is signed under a delegation that is registered, not ended, not withdrawn | | yes | yes (its own) |
| the call names this service; its deadline has not passed and is not further away than allowed | yes | | yes |
| the call is for a service its delegation was issued for (R8) | | | yes |
| the call's identifier was not used before (R5) | | | yes |
| the request is signed by a service key that a known host certified, and host and service are the ones the call names | | yes | yes |
| request and call agree on action and parameters (R6) | | | yes |
| the person is enabled and not blocked; R10 | | yes | |
| limits on how much an agent asks | | | yes |
| mode from rating and ceilings (R4) | | | yes |
| the approval is over exactly this request, by the person the call's delegation names | yes | | |
| the approval's key fits the rating (R4) | yes | | |
| at the moment of acting: the deadline has not passed, and nothing was carried out for this call's identifier before | yes | | |
| the clearance is over exactly this request, fresh, and by the key the approvals CA certified as `broker` | yes | | |
| what arrives over the connection as the broker's is signed by that key | | | yes |

**Withdrawing.** A person withdraws in pledge, which stops signing for that
delegation at once; that alone is enough, since nothing is carried out
without pledge (R1). pledge also tells the broker, which then stops passing
requests on. An administrator withdraws or blocks at the broker; pledge
learns of it over its connection, which it holds whenever the machine is
awake, and stops as well. A block or a withdrawal is in force from the
moment it is made, also when the broker cannot store it; the administrator is
then told that it is in force but not stored (`crates/p-age/SPEC.md`). A service never needs a list of what was
withdrawn: without a clearance it does nothing, and the broker gives none.
The 90 days of a person's certificate are only what remains if the broker
itself fails at this.

What a person relies on when they withdraw in pledge is the word of the front
end they use. pledge's command line and app take whoever answers on
`control.sock` for pledge, so a program of the person's account can answer in
its place, report the withdrawal as done and keep it from pledge, which then
goes on signing under the delegation; what a front end lists over that socket
afterwards is that program's too (`crates/p-ledge/SPEC.md`, section 7, "Who
answers on `control.sock`"). pledge's record is no proof against such a
program either (the same specification, section 6). The other side is the
broker: its register records each withdrawal with when it was made and by
whom, the person's own pledge or an administrator (`crates/p-age/SPEC.md`,
"What it keeps"), but no verb of `page` shows it for one delegation: `page
status` counts, and `page delegations` is not built. An administrator who has
to be sure withdraws the delegation (`page withdraw`) or blocks the person's
delegation key (`page block`) at the broker; neither passes through the
person's account.

**Checked with OpenSSH 10.2**, with keys in files: a signature by a
certified key verifies against a single CA line; the same signature is
refused for another person's name, another namespace, changed data, an
expired certificate and a revoked key; two certified keys of one person are
told apart by name; a person's key can issue a certificate for an agent's
key, and that does not verify through the approvals CA. A host key certifying a
service's key is that last mechanism again, with the host key in the place
of the person's. **Not checked:** any of it with keys in a Secure Enclave;
an SSH host key in the issuing role (it is an ordinary key, so expected to
work).

## 6. What runs where

| Place | Runs | Holds |
|---|---|---|
| the person's machine | pledge | the person's keys, in hardware; the ceilings of their delegations; the calls it has signed for; the record |
| the sandbox | the agent | its key and certificate |
| a host | a service | its own key, with the certificate the host key issued for it; the approvals CA's public key |
| the broker's host | the broker (`page`); a job that reads group memberships where the site keeps them and writes them in the form `page load` takes | its key, with the certificate the approvals CA issued for it; its TLS certificate; requests waiting for a person, until their deadlines; persons and their keys, hosts with their keys, and which groups may use which service on which host, from the site project; who is in which group, from the site project or the directory; for each of these where it came from and when; the register of delegations |
| the site's provisioning | the site project, the roll-out | |
| the issuer: the operator, at a converge (section 10). Never the broker's host, and no host that is always on | the approvals CA; the site's SSH CA | the approvals CA's key; the site's SSH CA key |

```
 person's machine                         broker's host
 ┌─────────────┐      (2) TLS, outbound  ┌──────────┐
 │   pledge    │────────────────────────▶│  broker  │
 └─────────────┘                         └────▲─────┘
                                              │ (3) TLS, outbound
 sandbox                                 ┌────┴─────┐ host
 ┌─────────────┐      (1) call           │ service  │──(4)──▶ target
 │    agent    │────────────────────────▶│          │
 └─────────────┘                         └──────────┘
```

1. The agent sends a call to the service.
2. pledge holds a connection to the broker whenever the machine is awake.
   Requests arrive on it; approvals, new delegations and withdrawals leave on
   it; blocks, renewed certificates, the names of the person's groups and
   the services' entries, each signed by its service and with its host's SSH
   certificate (`approval-formats.md`, section 13), arrive on it. The broker
   carries the entries and cannot alter them: which key is a host's never rests
   on the broker's word.
3. The service sends its request to the broker and receives approval and
   clearance, or a refusal.
4. The service carries the action out by its own means.

The agent and pledge are never in contact once the agent runs. The broker
never reaches a target.

### Flows

**A. Starting an agent**
1. The person picks groups and the two ceilings; a presence check.
2. pledge creates the agent's key, issues the certificate and registers it
   with the broker.
3. The person starts the agent in its sandbox with key and certificate.
   pledge keeps neither.

**B. An action**
1. The agent signs a call and sends it to the service.
2. The service checks that the call names it, rates the action for these
   parameters, and signs a request: the call and the rating. It sends the
   request to the broker.
3. The broker checks (section 5) and passes the request to the person's
   pledge, or refuses. If that pledge is not connected, the broker keeps the
   request until its deadline and passes it on as soon as the pledge
   connects.
4. pledge checks (section 5) and derives the mode:
   - `refuse`: it answers no;
   - `automatic`: it signs with the automatic approval key;
   - `ask`: it asks; if the person agrees, a presence check, and it signs
     with the confirmed approval key; if the person declines, it answers no.
   In every case it records what happened.
5. The broker adds its clearance and returns both. The service checks
   (section 5) and carries the action out.

If the deadline passes first: the service answers the call with "expired",
pledge closes the dialog and records the request as expired, the broker
forgets it. Each of the three watches the deadline itself.

**C. Withdrawing (U3)** As described in section 5.

**D. A lost machine (U4)** An administrator blocks the person's keys at the
broker, then replaces them in the site project: the person makes new keys on
the new machine, the administrator enters them, the roll-out certifies them.
Delegations of the old machine end with its delegation key.

**E. Renewal** At a converge the issuer issues fresh
certificates for every enabled person's approval keys that have fewer than
60 days left; pledge receives them over its connection. A disabled person gets none.

## 7. Numbers (proposals)

| What | Value | Enforced by |
|---|---|---|
| a delegation's validity | 8 hours by default, 24 at most | pledge when issuing; broker and pledge when checking |
| a call's deadline | the agent's choice; 2 minutes ahead is a sensible default, more than 10 is refused | service, pledge |
| a clearance | issued when the approval comes back; good for 60 seconds | service |
| a person's certificate, and the broker's | valid 90 days; renewed at any converge once fewer than 60 remain; an alert when one nears its end | the issuer, with the approvals CA's key |
| a service's certificate | valid 30 days, renewed once 20 have passed. Provisioning installs the service and runs `probe setup` once as root, which reads the host key and certifies the service's key; a root timer on the host runs the same command again, with no arguments from outside. Nothing off the host is needed and it does not wait for a converge (a converge may renew too; nothing relies on it). The service's account never reads the host key. `sys kit` reports the days left; fewer than 5 is a warning | the host key, on the host |
| requests the broker keeps for a pledge that is not connected | until each one's deadline; per agent as many as the setting below, further ones are refused | broker |
| how long used identifiers are remembered | until the call's deadline; kept on disk across restarts | service, pledge |
| tolerated clock difference | 60 seconds, for "more than 10 minutes ahead" and for a certificate whose validity starts in the near future. It never extends a deadline: a party refuses to sign or to act as soon as its own clock says the deadline has passed | all |
| dialogs on screen | one | pledge |
| requests waiting per agent | a setting, 5 by default; further ones are refused | pledge (its own setting, per person); the broker (the site's setting) |
| declines before an agent is muted | 3 within 10 minutes; then its requests are refused without a dialog for 10 minutes and the person is told | pledge |
| what a dialog shows | a field whole, up to the formats' limit for it (a parameter 512 bytes, the claim 200 characters); the parameters of a call together at most 2000 characters; service, host and action together at most 240 characters (`approval-formats.md`, section 3); longer is refused, never cut | pledge, and the service before it asks |
| a command's run (U6) | 60 seconds by default, 10 minutes at most; 1 MiB of output | service |
| the record on the person's machine | kept one year | pledge |
| group memberships at the broker | read again every 5 minutes | the job beside the broker |

## 8. Stages

Each stage is usable by itself and is the test of the one before.

1. **One Linux machine, keys in files.** pledge in its development form
   (p-ledge, order of work, step 2), `probe` with the verbs p-rover has, an
   agent in a sandbox on the same machine. No broker, no approvals CA: the
   service's allowed-signers file lists the one person's two approval keys
   directly, and there is no R10 because the machine has one person. This
   proves calls, requests, approvals, ratings, deadlines and the record.
   The model and the signer may share one user there (R2).
2. **The person's machine is a Mac.** Keys in the Secure Enclave, presence
   checks, dialogs. The broker (`page`) between the Mac and a Linux host,
   with its register and with hosts and persons from a file. The signer
   runs apart from the model (R2).
3. **A site.** The approvals CA and certificates, the roll-out from the site
   project to broker, hosts and pledge, R10 from the site's model, renewal,
   blocking.
4. **The command (U6)**, and verbs beyond p-rover's.

## 9. Later, and what the stages must not close off

- **Requests between persons** (a user asks an administrator for a password
  reset), and **a second person's approval** for an action. For these a
  request names who asks as either an agent of a person or a person, and a
  clearance names every person whose approval is needed; the stages use one
  of each form and must not assume there can be no other. R8 then gains a
  second case: a person the site's rules let ask.
- **An agent proposing its delegation, or asking for more.** The answer is a
  new delegation from the person; the agent changes nothing itself.
- **Sandboxes provided by the site**, as a program of its own.
- **A service reporting back what it did with an approval.** Not there yet:
  over the broker it would be a fifth signed document, from the one party
  the design already trusts, after the fact, and it protects nothing. The
  record says what the person's machine agreed to.
- **A second approving device** per person, so that a closed laptop does not
  stop an agent. It would change the names in certificates first:
  `<person>:confirmed` names a person, not a device.
- **Encryption through the broker**, so that it does not see what is asked.
- **pledge on Linux** with a FIDO2 token.

## 10. Decided, and open

Decided since the first draft, and worked in above or in the crates'
specifications:

- An agent reaches a service by MCP over HTTP. The call and its signature
  travel in the tool call's `_meta`, not in HTTP headers; the tool's
  arguments must equal the signed call. The sandbox allows connections to
  services and nowhere else.
- In the sandbox a small program (`pact`, of the crate p-act) holds the
  agent's key and certificate, signs each call and is the only thing there
  that talks to services. The model never sees the key. That program sets
  the deadline from its own setting; the model may ask for a shorter wait,
  never a longer one.
- What a model can be told of a call's outcome is a closed list: `done`,
  `declined`, `expired`, `refused` (with its class), `unavailable` (nothing
  was done, and trying again is safe), `failed` (the call was approved and
  the action was started, and it did not complete: there is no result,
  something may have happened on the host, and the exact cause is in the
  service's log and the host's audit lines under the call's identifier; an
  agent must not blindly repeat an action that changes something) and
  `unknown` (the call was sent; whether it ran is not known;
  only the signer makes this one, and its text tells the model to find out
  by a query before repeating anything that changes something). While the
  signer waits for an answer it tells the model's client so at a fixed
  interval with one fixed text; nothing a service says reaches the model
  that way.
- What an agent learns of a "no" is coarse: declined, expired, refused as one
  of a few classes, unavailable. pledge and the broker give a service their
  exact reasons, and the exact reason is in the person's record; an agent is
  not trusted, and exact reasons would tell it where ceilings, limits and
  delegations lie.
- Key and certificate get into a sandbox on another host over the SSH
  connection the person starts it through, on standard input.
- There is one broker per site. It learns of hosts and their keys with the
  roll-out, like everything else. Its clearance says "passed" and nothing
  more.
- The issuer is the operator at a converge: the approvals CA's key is used there
  and nowhere else, and no host that is always on holds it. No host that is
  always on holds the site's SSH CA key either, and never the broker's host:
  that key is the issuer's, used at a converge and nowhere else
  ([host-keys-reach-pledge-as-ssh-host-certificates](adr/host-keys-reach-pledge-as-ssh-host-certificates.md)). Certificates
  the approvals CA issues are valid 90 days and renewed at any converge once
  fewer than 60 remain, with an alert when one nears its end. Nothing
  scheduled depends on a converge: the broker's data from the site project
  arrives when the broker's host is converged, and stopping someone at once
  is `page block` (for a leaver: block, then a limited converge of the
  broker's host, then the rest). Stages 1 and 2 need no issuer.
- A service's key is certified by its host's key (section 5), not by the
  approvals CA. pledge knows a host's key from the host's SSH host certificate in
  a service's entry, not from a signed list
  ([host-keys-reach-pledge-as-ssh-host-certificates](adr/host-keys-reach-pledge-as-ssh-host-certificates.md)).
- On a site with a directory, who is in which group comes from the
  directory, through the job beside the broker (section 6).
- Settings files are JSON for all three programs (`pledge`, `probe`,
  `page`): one object, an unknown member refused, the file refused if anyone
  but its owner or root can write it. A person cannot comment in them; a
  site's roll-out renders them.
- The model and the signer are not separated in stage 1 and are separated
  from stage 2 on (R2 says what stage 1 leaves open).
- The broker listens for services and pledges on one address; the first
  message says which exchange a connection carries
  (`approval-connections.md`, section 4).
- The broker is built on tokio and rustls; `pact` uses an HTTP client crate
  instead of one written here.
- **TLS between an agent and a service on another host** (the owner's
  decision). Every site has a certificate authority for its hosts; it is
  part of the site model, and which authority and which lifetimes is the
  administrator's configuration. Every service of a site (the broker,
  a service on a host, a proxy in front of one) presents a certificate
  under the site's **one** TLS root, issued for the host's DNS name and
  renewed automatically. There is no pinned certificate and no site
  without an authority. The sandbox is given that root with the agent's
  key (the bundle's `tls_root`), and the signer verifies chain and name
  under it, TLS 1.3 only. A site that wants a public certificate for
  browsers gives the agents' path a certificate under the site root; a
  bundle carries one root. More than privacy depends on this connection:
  what a service tells the signer of a call's outcome is not signed, so
  what a model is told rests on it. In stage 1 it is loopback.
  - A service that listens for agents elsewhere is given a certificate and
    its key as two files. Without them it listens on loopback only; with
    them on any address, TLS 1.3 only, without a client certificate: who
    calls is the signed call and nothing else. It reads the two files
    again every 60 seconds, so a renewal needs no restart; a pair that is
    refused is not used and the one in use is kept. A refused reading is
    made again 5 seconds later and only that one is logged: a replacement
    is two writes, and a reading between them meets two halves.
  - **A service does not judge whether its own certificate is in its
    time.** It accepts a pair when the key matches the certificate; an
    expired certificate is refused by the signer, and the agent is told
    `unavailable`. Watching the remaining life of certificates is the
    site's monitoring.
  - **Revocation.** Neither the signer nor a service fetches anything.
    What stops a host is that it is taken out of the site's hosts: it is
    in no new bundle, and the broker refuses its requests; a bundle lives
    at most a day. Decided in principle for stage 3, not built: the
    authority's revocation list as a file on the broker's host, handed by
    the broker unjudged to every signed-in pledge, verified by pledge
    under the TLS root and written into every bundle (a new optional
    member `tls_crl`); a list past its time is still used and said so,
    and never stops anything by being old.

Open:

- **Decided here:** which groups may use a service is a required `groups`
  parameter on the service's binding, and that is its one home (finer rules
  per action or noun only when one is needed). Fundament's model has the
  home for a person's four keys, the broker as a service type and the host
  key certifying a service's key.
- **How a command (U6) is matched against grants.** "As sudo matches" is not
  a design: it makes the broker a second sudo matcher, and gives the service
  a sudo rule as wide as every group grant on its host. Stage 4.
- **Where exactly the lines between the levels of a scale run.** The
  examples in R4 are a start, not a definition. To be settled with the first
  real verb table.
- **Not checked** (section 5): keys in a Secure Enclave in every role this
  design gives them.
- **The interfaces.** The formats of call, request, approval and clearance
  are in [`approval-formats.md`](approval-formats.md); the exchange of a
  request and its answer, and the broker's two connections, are in
  [`approval-connections.md`](approval-connections.md), a draft, which also
  holds the parameters of the stage-1 socket. Still proposals of the crates:
  agent to service (p-robe). The record and the control socket are pledge's
  ([`crates/p-ledge/SPEC.md`](../crates/p-ledge/SPEC.md), sections 6 and 7).
  The agent-side signer is
  [`crates/p-act/doc/pact.md`](../crates/p-act/doc/pact.md).
  The administrator's socket to the broker, `admin.sock`, is in
  [`crates/p-age/SPEC.md`](../crates/p-age/SPEC.md).
