---
id: city-mail-as-a-procession-service
title: The city mail as the first catalogue of a general command service, and the MVP that carries it
date: 2026-12-03
status: proposed
---
# The city mail as the first catalogue of a general command service, and the MVP that carries it

## Context

The operator wants an agent outside the city, on their Mac, to read and
write the city's mail as `human`: list the inbox, peek, read, mark read,
send and reply. The agent signs each call with `pact`, the operator approves
it in `pledge`, and a service in the city guest runs the city's mail. After
the decision comes an MVP that completes exactly the mechanisms this use
needs, end to end, on the first cut of [`mvp-install.md`](../mvp-install.md).

**This is the second form of the draft.** The operator answered the first
form's six questions on 2026-12-03. Q2, Q3, Q4 and Q5 are decided and stand
below as decided, with what follows from them. Q1 and Q6 came back with
questions of the operator's own, answered anew here: whether the service can
be general (a catalogue of commands, the mail its first catalogue), where
that catalogue lives, whether it calls gc's command line or the HTTP API of
gc's supervisor, and whether a delegation should narrow parameters (for the
mail: the recipients) instead of a list in the service's settings.

What the city mail is (gc 1.5.1, read from `gc mail --help` and the help
of each subcommand, and from the supervisor's `/openapi.json`, on
2026-12-03):

- Mail is beads of type `message` in the city's bead store. The store is
  owned by the city's account, mode 0700; every agent of the city runs
  under that one account.
- `inbox [session]`, `peek <id>`, `read <id>` (marks read), `mark-read <id>`,
  `send <to> -s -m` and `reply <id> -s -m`, each with `--json`. `send` takes
  `--from`; `reply` has no `--from` and takes its sender from
  `$GC_SESSION_ID`, `$GC_ALIAS` or `$GC_AGENT`, else `human`. `send --all`
  broadcasts; `--notify` asks for a wake of the recipient.
- **gc's supervisor serves an HTTP API on `127.0.0.1:8372`** with the same
  mail operations under `/v0/city/{cityName}/mail`: list, get, read,
  mark-unread, archive, delete, send and reply. Its OpenAPI document
  declares no security scheme, and both send and reply take a `from` member
  in their body.
- **Nothing in gc ties `human` to the operator.** Any process under the
  city's account can send as `human` with `--from human`; by the API's own
  description, so can any process on the guest that reaches its loopback
  port. A mail from `human` is the operator's word to the city by
  convention, not by any check. What this ADR adds is an approved path from
  the Mac; it does not make `human` unforgeable inside the guest. That is
  gc's to change, not procession's (a point for the mayor, below).

What the approval system gives (`doc/approvals.md`): a call is approved by
its person's own machine (R1), rated by the service on three scales (R4),
good for one request (R5), shown whole or refused (R9), and recorded on the
person's machine (R12). A delegation is for the services it was issued with,
kept and checked by pledge
([`a-delegation-is-for-the-services-it-was-issued-with`](a-delegation-is-for-the-services-it-was-issued-with.md)).
The highest automatic ceiling a person can set is `internal`, `recoverable`,
`brief` (`doc/approvals.md`, section 3).

What the shared service layer gives (`crates/p-act/src/service/`): a service
is a value of the trait `Actions` with a name, a catalogue of `ToolSpec`
(action, title, description, worst-case rating, `host_text`, the parameters
and their positions), instructions, a rating per call and a perform step.
`check_catalogue` refuses a listing `pact` would drop. `player` is built on
it; probe has its own verb table in code (`crates/p-robe/src/table.rs`),
from which its catalogue, dispatcher and sudo rule are derived.

What the first cut is (`doc/mvp-install.md`, sections 1 and 15): `page` on a
broker guest, `player` and its service on a second guest, `pledge` and
`pact` on the person's Mac. Nothing of it has run on a host.

### Decided by the operator on 2026-12-03

- **Q2, b. Sending and replying as `human` are rated `recoverable`.** With
  the default automatic ceiling pledge asks; a delegation whose automatic
  ceiling the operator raises may send unasked.
- **Q3, a. Reading is `internal`; marking read is `recoverable`.**
- **Q4. pledge is safe inside the operator's own account**, which is
  decided: `crates/p-ledge/SPEC.md` section 8 and the ADRs
  [`mac-process-split`](../../crates/p-ledge/adr/mac-process-split.md),
  [`mac-key-handles-and-the-identity-on-the-same-mac`](../../crates/p-ledge/adr/mac-key-handles-and-the-identity-on-the-same-mac.md)
  and
  [`mac-keys-after-first-unlock`](../../crates/p-ledge/adr/mac-keys-after-first-unlock.md):
  Secure Enclave keys, two key holders and the dialog as programs of their
  own, key handles in the keychain readable only by pledge's code signature.
  The risk the first form named (an agent reads the approval keys and signs
  its own approvals) holds for keys in files only, the transitional form. No
  second macOS account, no pledge as root. The MVP runs pledge with the
  signed Mac key holder and its dialog; its first step on the Mac is the
  hand check
  [`first-approval-on-a-mac.md`](../../crates/p-ledge/doc/first-approval-on-a-mac.md).
- **Q5, a. The city guest is a host of the c-it-work site**, with the first
  cut's broker.

## Decision

Proposed, nothing decided: the options and a recommendation for each open
question, then the questions to the operator.

### The service

```mermaid
flowchart LR
  subgraph mac["operator's Mac"]
    model["agent's model, in its sandbox"] -- "MCP, stdio" --> pact["pact"]
    pledge["pledge, key holders, dialog"]
  end
  subgraph b["broker host of c-it-work"]
    page["page"]
  end
  subgraph g["city guest, a host of c-it-work"]
    svc["command service, serve (own account)"] -- "sudo, one rule per catalogue" --> run["run mail VERB (city account)"]
    run -- "argv, no shell" --> gc["gc mail"]
  end
  pact -- "TLS, signed call" --> svc
  svc -- "TLS, request" --> page
  pledge -- "TLS" --> page
```

The first form's option B stands as the shape: a service of its own on the
shared layer, under an account of its own, that reaches the city's account
only through one sudo rule to a runner. Probe (option A) and gc's remote
interface without approval (option C) were not taken up by the operator and
are not repeated. What is new is that the service is general.

#### Q1a. One general service, and where its catalogue lives

The service runs a catalogue of commands. A catalogue entry is what the
operator names: the verb, the command line, the parameters, the rating, and
the parser of the output. The mail is the first catalogue. Where the
catalogue lives decides who sets the ratings.

**1. The catalogue in code, as probe has it (recommended).** Each catalogue
is a module of the service's crate: its `ToolSpec` list, a function that
builds the argument vector from checked parameters, a rating function per
call, a parser that turns the command's output into the answer, and the
account it runs as. Settings choose which compiled catalogues are on at a
host and fill only site values (the city's path, the account's name).

- Protects: a rating is set where the command's code is reviewed and
  released, as for probe and player; the trust table of `doc/approvals.md`
  section 4 (a service is trusted to rate honestly) keeps meaning the code.
  A parser is code that can check what it reads (the mail is addressed to
  `human`, the reply's sender is `human`), which no file can express. A
  rating can depend on the parameters, as probe rates concrete paths.
- Costs: a new command is a change of the crate and a release. The crate
  carries the general part (settings, catalogue selection, the runner's
  sudo entry, the per-catalogue account) once; the first catalogue pays for
  it.

**2. The catalogue as a file that fundament rolls out.** A JSON file per
host, root-owned, read at start: per verb an absolute program, an argument
template, per parameter a pattern and a length, a fixed rating, `host_text`,
and one of a few parsers built into the service (JSON passed through,
lines, nothing).

- Protects: a new command needs no release; the site's administrators add
  one in the site repository.
- Costs: **whoever writes the file sets the ratings.** A verb rated
  `open`, `none`, `none` in the file runs unasked under every delegation for
  that service; the service is trusted to rate honestly, and with a file
  that trust moves from the code's review to the site repository's writers
  and to root on the host. A rating is fixed per verb, never per parameter.
  No parser can check the mail's own rules (addressee, sender); those would
  need code anyway. The file and the sudo rule are both fundament's, so the
  file cannot reach beyond the sudo rule, but it chooses the rating of
  everything inside it. The file form needs its own schema, validation,
  and a row in the threat table.

**3. Both.** Catalogues in code, plus a file form for commands that need
no check of their own. Costs both; nothing in this use needs the file.

**One process or one per catalogue.** With option 1, one process per host
carries the catalogues on at that host, each with its own run-as account and
its own sudo rule (`<service> run <catalogue>`, nothing else). Taking over
the service's account is then every catalogue of that host. One process per
catalogue keeps them apart at the cost of an account, a port, a TLS pair and
a key each. For the MVP only the mail catalogue is on, so the two are the
same; the choice is made when a second catalogue comes to a host that
already carries one.

**Where probe stands.** Probe is already a service with a catalogue in
code. It stays what it is: one host's diagnostics, run as root, also the
person's own way in by sudo. The general service runs under non-root
accounts and is reached by agents only. Whether probe's verbs later become
a catalogue of the general service is not proposed.

#### Q1b. gc's command line or the supervisor's HTTP API

**1. The command line, by sudo, as the city's account (recommended).** The
runner runs `gc mail` by absolute path, as an argument vector, with
`--city` fixed, `--json`, and an environment it builds itself (no `GC_*`
variable from outside).

- Protects: the boundary is one sudo rule from the service's account to one
  program, which procession controls and the site's sudo rule names. The
  runner's checks (addressee, sender, no `--all`) stand between the
  service's account and the store.
- Costs: one process per call; the runner parses gc's `--json` output, whose
  form is gc's and can change with a gc release.

**2. The HTTP API on `127.0.0.1:8372`.** The service calls the supervisor
directly; no sudo rule, no runner process.

- Protects: no second privilege on the host; gc's API is the documented
  remote surface.
- Costs: by its OpenAPI document the API declares no authentication and
  takes `from` on send and reply. A service that uses it holds no privilege
  that any other process on the guest lacks, so the service's account
  stops being the boundary: whatever reaches the port reaches `human`
  without procession. The runner's checks would sit in the service process
  itself. Until gc authenticates its API, this option adds nothing to the
  sudo boundary that option 1 does not already give, and option 1 does not
  depend on the API's openness.

Either way, the open API is a fact on the guest today, and it is the
mayor's to take to gc (below). It does not change what the service does.

### Q6. A delegation that narrows parameters

With Q2 decided as `recoverable`, a delegation whose automatic ceiling the
operator raises sends mail as `human` unasked. What then bounds a misled
agent is no longer the dialog but what the delegation and the service let
through. The first form proposed a list of recipients in the service's
settings. The operator asks whether the delegation should narrow parameters
instead.

**a. A list in the service's settings.** The service refuses a recipient
not on it.

- Protects: the service enforces it whatever pledge does, also against a
  program that signs automatic approvals without pledge.
- Costs: one list for every person and every delegation; a change is a
  settings change by fundament and a restart. The person cannot narrow one
  agent more than another.
- Changes: the service only.

**b. The delegation narrows parameters, kept and checked by pledge
(recommended).** At `pledge agents start` the person names, per service and
action, a parameter and the exact values it may take (for the mail:
`mail_send` `to` is `gastown.mayor`). pledge keeps it in its entry of the
delegation, beside the ceilings and the services, as
[`a-delegation-is-for-the-services-it-was-issued-with`](a-delegation-is-for-the-services-it-was-issued-with.md)
keeps the services. pledge refuses a request whose parameter is outside the
narrowing, after the call verifies and before the ceilings are looked at,
with a new reason `parameter-not-delegated`, a verdict stored and answered
again like `ceiling`. A parameter the delegation does not narrow is not
narrowed. Values are exact strings, no patterns, so the dialog can show
them whole.

- Protects: what passes unasked is what the person named for this agent,
  for its lifetime. A raised automatic ceiling with `to` narrowed to the
  mayor sends unasked to the mayor and asks for nothing else; it refuses
  every other recipient.
- Costs: it has the standing of the ceilings and the service binding:
  pledge's own store and check on the person's machine. Whoever can sign
  automatic approvals without pledge is not held by it (the key holder's
  parent process, below).
  A copied delegation key is held by it, since the copy still needs pledge's
  approval.
- Changes:
  - **p-act.** A `ParamSpec` says whether its position may be narrowed.
    pledge needs the names of a service's narrowable positions to turn
    `to` into a position; the proposal is that the service entry
    (`doc/approval-formats.md`, section 13) carries them per action, signed
    with the entry. The entry's reader refuses a member it does not know
    (`crates/p-act/src/service_entry.rs:201`, `crates/p-act/src/object.rs:178`),
    so this is a version 2 of the entry's document, read by the broker and
    by pledge, and sent by every service. The document's bound of 4 KiB
    (`crates/p-act/src/service_entry.rs:25`) holds the mail's few names. The
    call and the request do not change: parameters stay a list of strings.
  - **The broker.** It reads and verifies entries with the same function
    (section 13), so it takes the new reader with its release. It does not
    learn the narrowing of a delegation, as it does not learn the service
    binding.
  - **pledge's dialog.** The question of `agents start` lists each narrowing
    beside the services and the ceilings, and `pledge agents list` shows
    it. The request dialog does not change: it shows the request whole, and
    a request outside the narrowing never reaches it. The first refusal
    `parameter-not-delegated` under a delegation is told to the person once,
    as `service-not-delegated` is.
  - **pact.** Nothing required. pact may later describe the narrowed values
    to the model; that is description, never a check.
  - **The service.** Nothing for the narrowing. It keeps its own outer
    rules in code: one recipient per send, a well-formed address, no
    `--all`.
- **Reply.** The recipient of `reply` is the original sender, not a
  parameter, so no narrowing could hold it. The proposal: `mail_reply` takes
  `to` as a parameter, the service checks that it is the sender of the mail
  replied to and refuses otherwise. The recipient is then signed in the
  request, shown in the dialog, and narrowed like `send`'s.

**c. The narrowing in the agent's certificate**, as a new extension the
broker and the service check as well.

- Protects: the service enforces it, as with a, and an administrator sees
  at the broker what a delegation may reach.
- Costs: a change of the agent's certificate and of three parties' checks
  (`doc/approval-formats.md`, sections 3.1 and 7); the binding ADR already
  names this as a later step for services. It can follow b without undoing
  it.

**Not a list in the settings beside b.** b with the service's outer rules in
code gives what a gave for the mail and leaves the person the choice per
agent. A site that wants a bound for every person can add a later.

### Rating of the mail catalogue

The tool names follow `check_catalogue`: the action's words joined by `_`.
Each value is the worst case. Q2 and Q3 decide the damage and the exposure;
disruption is unchanged from the first form.

| Tool | Parameters | Exposure | Damage | Disruption | Result can carry others' text |
|---|---|---|---|---|---|
| `mail_inbox` | none | `internal` | `none` | `none` | yes |
| `mail_peek` | id | `internal` | `none` | `none` | yes |
| `mail_read` | id | `internal` | `recoverable` | `none` | yes |
| `mail_mark_read` | id | `open` | `recoverable` | `none` | no |
| `mail_send` | to, subject, body | `open` | `recoverable` | `brief` | no |
| `mail_reply` | id, to, subject, body | `open` | `recoverable` | `brief` | no |

- Every tool is within the highest automatic ceiling a person can set
  (`internal`, `recoverable`, `brief`). With the default automatic ceiling
  (`open`, `none`, `none`) every call is asked. A delegation whose
  automatic ceiling is raised to the highest reads, marks, sends and
  replies unasked, within its services and its narrowing (Q6).
- **The mail's text in a result is text the service did not write.** City
  agents write it, and it reaches the Mac agent's model. A city agent led
  astray can write text that leads the Mac agent to propose a mail as
  `human`. With an asked send the dialog bounds it (R9). With an automatic
  send, the narrowing of Q6 bounds where it can go, and the record and the
  service's log show it after the fact. The operator decided on 2026-11-30
  that the escaping of such text is enough for now, to be looked at again
  with the agent sandbox.
- **Who may call.** The service performs only for one configured person,
  the operator's login, checked at perform where the caller is verified
  (`a-service-rates-with-the-caller-and-again-before-perform`). It grants
  nothing by groups, so it does not wait for R10 at the broker.
- **The size of a mail.** A parameter is one line of at most 512 bytes
  without control characters, the parameters of a call at most 2000
  characters together (`doc/approval-formats.md`, sections 2 and 3). So
  `body` is a list: each element one paragraph, the service joins them with
  a blank line. A longer mail is refused, never cut.
- **The runner's checks**, from the first form, unchanged: the mailbox is
  always `human`; before `peek`, `read`, `mark-read` and `reply` the runner
  checks that the message is addressed to `human`; `send` passes
  `--from human`; after `reply` the runner reads the new message back and
  reports `failed` if its sender is not `human`. New with Q6: `reply`
  checks that `to` is the sender of the mail replied to.

### The Mac after Q4

The MVP's Mac is the operator's own account with pledge in its Mac form:
the signed key holders and dialog that `config.json` names, keys in the
Secure Enclave, handles in the keychain. The agent runs in the operator's
sandbox, which normally gives it neither the operator's SSH keys nor the
SSH agent socket.

What stays open, as the operator named it, and what each means for this
use:

- **Programs identified by code signature are not built**
  (`crates/p-ledge/SPEC.md`, section 11). pledge cannot tell which program
  connects to its sockets by signature. On the SSH agent socket that means
  pledge cannot offer the operator's guest login to the operator's `ssh`
  and refuse it to an agent's.
- **An agent calls the same `/usr/bin/ssh` as the operator.** Even with
  identification by code signature, both are Apple's `ssh`; a rule per
  program does not tell them apart. Today an agent on the Mac reaches the
  guest over SSH only through an exception the operator opened in its
  sandbox for this work. The command service is what lets that exception go:
  with it, the agent's only way to the city's mail is a call through pact.
- **Whether the key holder refuses a parent process that is not pledge**
  is the operator's open decision and is not decided here. It bears on this use: the signed key
  holder answers whichever process starts it, so a program of the operator's
  account that starts it gets signatures of the keys that do not ask, which
  are automatic approvals that neither pledge's ceilings nor its service
  binding nor the narrowing of Q6 ever saw. Whether the agent's sandbox lets
  it start the key holder program was not looked at. As long as that question
  is open, an automatic `mail_send` rests on the sandbox, not on pledge alone.

How this changes the threat table of `doc/approvals.md` section 4: the row
"Malware in the person's session" describes the file form ("with keys kept
as blobs in files"). For the Mac form that row is what
[`doc/keys-on-a-mac.md`](../../crates/p-ledge/doc/keys-on-a-mac.md) says,
with the key holder's parent process as its open part. This draft changes neither
document.

### What of the approval system comes first

By the stages of `doc/approvals.md`, section 8, for this one use:

| Stage | Part | This use needs it | State on `agent/main` |
|---|---|---|---|
| 1 | calls, requests, approvals, ratings, deadlines, the record | yes | built |
| 2 | the broker `page` | yes: the Mac and the guest are two machines | built; never run on a host |
| 2 | keys in the Secure Enclave, presence check, the dialog window | yes (Q4) | the key holder and the dialog program are built; run once, signed by hand; not in a release's archive or package |
| 2 | programs identified by code signature | no for the MVP; it is what lets pledge's SSH agent socket tell programs apart | not built |
| 3 | persons' certificates from the site CA, `pledge setup` from a site bundle | yes, as the first cut has them | built |
| 3 | R10 at the broker, the group job, renewals | no: the service checks the person itself | not built |
| 4 | the command (U6) | no | not built |
| - | a delegation that narrows parameters (Q6 b) | yes, before any automatic send | not built |

### Scope of the MVP

**Built and used as it is:** the formats and the shared service layer
(`crates/p-act`), the broker (`crates/p-age`), pledge with its broker link,
delegations, service binding, service entries, key holder and dialog
(`crates/p-ledge`), pact with `stdio` and `serve`
(`crates/p-act/doc/pact.md`), the release scripts of `ci/package`.

**Missing:** the general command service with the mail catalogue (Q1); the
narrowing of parameters in pledge and its member in the service entry
(Q6); a first run of everything section 15 of `mvp-install.md` lists as
not verified that this path crosses; a role for the service in fundament.

**Not needed for this use:** `player` and the p-layer guest, probe, R10,
renewals, U6, a second macOS account. Programs identified by code
signature and the key holder's parent process bear on it (above) but do not block the MVP when
every send is asked.

**In order:**

1. The operator decides Q1a, Q1b and Q6.
2. The broker host of c-it-work runs: `mvp-install.md` sections 6, 8 and 9,
   and the Mac's pledge connects to it (section 11). This is the first
   cut's own work and comes first whatever is decided here.
3. On the Mac: pledge with the signed key holder and dialog, run once as
   `crates/p-ledge/doc/first-approval-on-a-mac.md` describes.
4. The command service is built with the mail catalogue, the runner with
   its checks, the setup step, a unit and an example settings file. Its
   check is a run of the runner against a throwaway city with real
   `gc mail`, not a stand-in.
5. Roll-out on the city guest as a host of c-it-work (below), then the
   service's check and its entry reaching pledge.
6. The operator's hand check with the default automatic ceiling, each step
   approved in the window: inbox, peek, read, mark read, send to the mayor,
   reply; one call declined, one left to expire, one call from another
   person's agent refused. After it the operator closes the SSH exception
   in the agent's sandbox.
7. The narrowing of Q6 in pledge and the service entry, then a second hand
   check with a raised automatic ceiling: a send to the mayor passes
   unasked, a send to another recipient is refused with
   `parameter-not-delegated`, a reply to a sender outside the narrowing is
   refused. Until step 7 the operator does not raise the ceiling for this
   service.

### Roll-out at c-it-work

What the service needs from fundament, by analogy with `player`'s role
(`mvp-install.md`, sections 2 and 10); each is to be agreed there through
the mayor:

- The city guest as a host of the c-it-work site, with its SSH host key, so
  that the service's setup can certify the service's key and pledge can
  verify the entry (Q5).
- A binding for the service on that host, with the required `groups`
  parameter (`doc/approvals.md`, section 10).
- The service's account, the unit, the settings rendered as JSON (which
  catalogues are on, the city's path, the run-as account), the TLS pair
  from the site's CA through a `LoadCredential=` drop-in, the root timer for
  the setup step, and one sudo rule from the service's account to the
  city's account for `<service> run mail` and nothing else.
- A reserved port for agents, proposed 8445 beside 8443 and 8444, open from
  the operator's Mac; outbound TLS from the guest to the broker host.
- The operator's person row with the four keys, as the first cut has it.

### Questions to the operator

Each can be decided on its own.

**Q1a. Where does the general service's catalogue live?** Options: 1, in
code, as probe has it, settings only switching catalogues on per host; 2, a
JSON file fundament rolls out, whose writer sets the ratings; 3, both.
Recommendation: 1. Consequence: 1, a new command is a release, the ratings
stay reviewed code, the mail's checks (addressee, sender) are possible; 2,
a new command needs no release, but whoever writes the site repository can
make any command in the sudo rule run unasked, and the mail's checks need
code anyway; 3, both costs. Blocks: step 4.

**Q1b. Does the service call gc's command line or its HTTP API?** Options:
1, `gc mail` by sudo as the city's account, as an argument vector; 2, the
supervisor's API on `127.0.0.1:8372`, which by its OpenAPI document has no
authentication and takes `from`. Recommendation: 1. Consequence: 1, one
sudo rule is the boundary and the runner's checks stand at it; 2, no sudo
rule, and the service holds nothing other processes on the guest lack.
Blocks: step 4.

**Q6. Should a delegation narrow parameters?** Options: a, a list of
recipients in the service's settings; b, the delegation names exact values
per parameter, kept and checked by pledge, the narrowable positions carried
in the service entry, `reply` given `to` as a parameter; c, the narrowing in
the agent's certificate, checked by broker and service too.
Recommendation: b. Consequence: a, one list for all, a change is a
roll-out; b, per agent and visible at `agents start`, a version 2 of the
service entry (broker, pledge and services take it together) and a new
refusal in pledge, and it
holds only where pledge makes the approval (the key holder's parent
process); c, the strongest and
a change of three parties' checks. Blocks: step 7, and with it every
automatic send.

## Consequences

- The workspace gains a general command service on the city guest, a
  crate, a fundament role, and one sudo rule per catalogue from the
  service's account to the catalogue's account. Taking over the service's
  account is sending six kinds of mail as `human`, no more, as long as the
  mail is its only catalogue on that host.
- With Q2 decided, a mail as `human` can go out unasked under a raised
  ceiling; it is recorded on the Mac under the call's identifier, and the
  service's log carries the same identifier. Before step 7 the narrowing
  does not exist, so the ceiling stays at its default for this service.
- The first cut's broker and the Mac's key holder and dialog are on this
  MVP's path and get their first run with it, unless the first cut runs
  them first.

### For the mayor, not the operator

- `gc mail send --from human` is open to every agent of the city, and the
  supervisor's API on `127.0.0.1:8372` declares no authentication and takes
  `from` on send and reply, so by its description any process on the guest
  can send as `human`. A mail that only the approved path can send as
  `human` needs a change in gc; until then the operator's approval record
  and the service's log, both under the call's identifier, tell an approved
  mail from another after the fact.

### Not verified

- Every `gc mail` behaviour above is read from its help text, not run.
- The API's openness is read from `/openapi.json`; only `GET /health` and
  `GET /` were requested. No mail was read or sent through it; whether a
  middleware outside the OpenAPI document checks the caller (for example
  the `X-GC-Request` header it lists) was not read; which other accounts
  exist on the guest was not looked at.
- Whether the agent's sandbox on the Mac lets it start pledge's key holder
  program (the path of the open question on the key holder's parent).
- Whether the city guest on `seven` can reach the c-it-work broker host, or
  be reached from the Mac on a new port.
- The size of the general service: not estimated beyond the first form's
  comparison with `player`'s service part.
