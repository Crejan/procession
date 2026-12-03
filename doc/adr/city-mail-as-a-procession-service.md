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

**This is the third form of the draft.** The operator answered the first
form's six questions and the second form's three on 2026-12-03 (below).
What stays open are two points the decision on Q6 opens and the operator has
not decided: how a narrowing is written and shown (Q7) and how large a
pattern may be (Q8). Until they are decided the status stays `proposed`.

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
  mail operations under `/v0/city/{cityName}/mail`. Its OpenAPI document
  declares no security scheme, and both send and reply take a `from` member
  in their body.
- **Nothing in gc ties `human` to the operator.** Any process under the
  city's account can send as `human` with `--from human`; by the API's own
  description, so can any process on the guest that reaches its loopback
  port. What this ADR adds is an approved path from the Mac; it does not
  make `human` unforgeable inside the guest. That is gc's to change, not
  procession's (a point for the mayor, below).

What the approval system gives (`doc/approvals.md`): a call is approved by
its person's own machine (R1), rated by the service on three scales (R4),
good for one request (R5), shown whole or refused (R9), and recorded on the
person's machine (R12). A delegation is for the services it was issued with,
kept and checked by pledge
([`a-delegation-is-for-the-services-it-was-issued-with`](a-delegation-is-for-the-services-it-was-issued-with.md)).
The highest automatic ceiling a person can set is `internal`, `recoverable`,
`brief` (`doc/approvals.md`, section 3).

What the shared service layer gives (`crates/p-act/src/service/`): a service
is a value of the trait `Actions` with a name, a catalogue of `ToolSpec`,
instructions, a rating per call and a perform step. A tool may describe its
parameters by position (`ParamSpec`: a name, a length, a pattern), and today
**a position's pattern is description for the model only**, which neither
`pact` nor the core checks; the service enforces its arguments in
`Actions::arguments_ok` (`crates/p-act/src/service/catalogue.rs:28-32`).
Probe's catalogue already carries a pattern derived from the same rule its
code checks (`crates/p-robe/src/rules.rs:29-43`).

What the first cut is (`doc/mvp-install.md`, sections 1 and 15): `page` on a
broker guest, `player` and its service on a second guest, `pledge` and
`pact` on the person's Mac. Nothing of it has run on a host.

### Decided by the operator on 2026-12-03

- **Q1a, 1. The catalogue lives in code**, as probe's does: each catalogue
  is a module of the service's crate; settings switch compiled catalogues on
  per host and fill site values only.
- **Q1b, 1. The service runs `gc mail` by sudo, as the city's account, as an
  argument vector**, never through the supervisor's HTTP API.
- **Q2, b. Sending and replying as `human` are rated `recoverable`.**
- **Q3, a. Reading is `internal`; marking read is `recoverable`.**
- **Q4. pledge is safe inside the operator's own account** in its Mac form
  (`crates/p-ledge/SPEC.md` section 8; ADRs
  [`mac-process-split`](../../crates/p-ledge/adr/mac-process-split.md),
  [`mac-key-handles-and-the-identity-on-the-same-mac`](../../crates/p-ledge/adr/mac-key-handles-and-the-identity-on-the-same-mac.md),
  [`mac-keys-after-first-unlock`](../../crates/p-ledge/adr/mac-keys-after-first-unlock.md)).
  No second macOS account, no pledge as root. The MVP's first step on the
  Mac is the hand check
  [`first-approval-on-a-mac.md`](../../crates/p-ledge/doc/first-approval-on-a-mac.md).
- **Q5, a. The city guest is a host of the c-it-work site**, with the first
  cut's broker.
- **Q6, b, widened. A delegation narrows a parameter**, kept and checked by
  pledge, **not only to exact values but by a pattern the person writes; the
  same means stand in the catalogue for what a parameter may hold at all.**
  The operator's reason: parameters are where an injection would come in, so
  the means to narrow them must be open, not a fixed list. The operator's
  conditions: a pattern always matches the whole value, never a part; the
  engine has no backtracking (Rust's `regex` crate, which runs in linear
  time), so no pattern can stall pledge or the service; a command still runs
  as an argument vector, never through a shell.
- **The key holder's parent process: a, widened.** The key holder accepts
  only a parent on an allowlist of code signatures, by default pledge alone;
  later pledge's Mac GUI can add to it. The list is guarded like the keys: a
  change only through pledge with a presence check, never a file another
  program of the operator's account can write. Its details are designed on
  their own, not here. Q6 b rests on it (below).

## Decision

Proposed. The decisions above stand as decided; what follows from them is
written out here, and Q7 and Q8 are open.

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

- **A general command service** on the shared layer, under an account of its
  own, that reaches each catalogue's account only through one sudo rule to
  its own runner (`<service> run <catalogue> <verb>`, nothing else). The mail
  is its first catalogue.
- **A catalogue is a module of the crate (Q1a):** its `ToolSpec` list with a
  pattern per position, a function that builds the argument vector from
  checked parameters, a rating function per call, a parser that turns the
  command's output into the answer and checks it, and the account it runs
  as. A rating is set where the command's code is reviewed and released; the
  trust table of `doc/approvals.md` section 4 (a service is trusted to rate
  honestly) keeps meaning the code. A new command is a change of the crate
  and a release.
- **The runner (Q1b)** runs `gc mail` by absolute path as an argument vector,
  with `--city` fixed, `--json`, and an environment it builds itself (no
  `GC_*` variable from outside). It parses gc's `--json` output, whose form
  is gc's and can change with a gc release.
- **One process or one per catalogue** is chosen when a second catalogue
  comes to a host that already carries one. For the MVP only the mail is on,
  so the two are the same. Taking over the service's account is then
  sending six kinds of mail as `human`, no more.
- **Probe stays what it is**: one host's diagnostics, run as root, also the
  person's own way in by sudo. Whether its verbs later become a catalogue of
  the general service is not proposed.

### One means for parameters: a pattern that matches the whole value

The operator's widening of Q6 puts the same means in two places: the
catalogue says what a parameter may hold at all, and a delegation narrows
it further for one agent. Both are checks, never description.

```mermaid
flowchart TB
  call["signed call: service, action, params"] --> pl["pledge"]
  pl -- "1. delegation, service binding (existing)" --> n["2. the delegation's narrowing: each narrowed position matches"]
  n -- "no" --> r1["refused: parameter-not-delegated (a verdict)"]
  n -- "yes" --> c["3. ceilings, dialog or automatic"]
  c --> s["the service"]
  s -- "4. the catalogue's pattern per position, then arguments_ok" --> rate["rate, perform"]
  rate --> argv["argument vector, no shell"]
```

**The rules, the same in both places**, in one function of `p-act` that
pledge and every service call:

- **Whole value.** A pattern holds a value only if it matches all of it. The
  pattern is first compiled on its own, so that it is one well-formed
  expression, and then used as `\A(?:<pattern>)\z`. `\A` and `\z` do not
  change under any flag the pattern sets (`(?m)` included), and a pattern
  that compiles alone cannot close the group it is put in. A pattern that
  does not compile is refused where it is given (at `agents start`, or as a
  catalogue the service refuses at its start).
- **Linear time.** The engine is the `regex` crate (already in the
  workspace: `regex = "1"` in `crates/p-rover`, `crates/p-usher` and
  `crates/p-roc`; 1.13.1 in `Cargo.lock`). It has no backreferences and no
  look-around, and its search runs in time linear in the value's length.
  A value is at most 512 bytes (`doc/approval-formats.md`, section 3). How
  large a pattern and its compiled form may be is Q8.
- **Argument vector.** A value that passes is still one element of the
  command's argument vector, never text a shell reads. A pattern narrows
  what reaches the command; it is not what keeps the command safe from its
  arguments.
- **Exact values beside patterns.** The operator's words ("not only to exact
  values") keep exact values. A narrowing of one position is a list of exact
  values and patterns; a value passes if it equals one of the exact values
  or one of the patterns holds it. How the person writes and sees the two is
  Q7.

### What changes, by party

**p-act** (`crates/p-act`):

- The whole-value check above, as one function with the engine's bounds
  (Q8).
- **A position's pattern in the catalogue becomes a check.** The core checks
  each position's pattern before it calls `arguments_ok` and before `rate`;
  a value outside it is refused as `params-not-accepted`, as the core
  refuses bad arguments today (`crates/p-act/src/service/core.rs:545-549`).
  `arguments_ok` stays for what a pattern cannot say (an identifier that
  must exist, a recipient that must be the sender). The doc text of
  `ParamSpec` and `ToolSpec::param_pattern` that calls the pattern
  description only changes with it. The listing gives the model the pattern
  anchored, `^(?:<pattern>)$`, since a JSON Schema `pattern` matches a part;
  for the model it stays description. Probe's pattern is already anchored
  and is the class its own code checks, so probe's behaviour does not change.
- **The service entry, version 2** (`doc/approval-formats.md`, section 13):
  per action, the names of the positions a delegation may narrow, signed
  with the entry. pledge needs them to turn `to` into a position. The
  entry's reader refuses a member it does not know
  (`crates/p-act/src/service_entry.rs:201`, `crates/p-act/src/object.rs:178`),
  so the reader takes versions 1 and 2, and the broker, pledge and the
  services take it with one release. The document's bound of 4 KiB
  (`crates/p-act/src/service_entry.rs:25`) holds the mail's few names. The
  call and the request do not change: parameters stay a list of strings.
- **The reason `parameter-not-delegated`** in pledge's closed list
  (`crates/p-act/src/exchange.rs:85`) and in the coarse outcome the agent
  learns, as `refused/not-allowed` like `service-not-delegated`
  (`crates/p-act/src/service/outcome.rs:141`). A reader that does not know
  it reads `unknown`.

**The broker** (`crates/p-age`): it reads and verifies entries with the same
function, so it takes the version 2 reader with its next release. It does
not learn the narrowing of a delegation, as it does not learn the service
binding.

**pledge** (`crates/p-ledge`):

- **`agents start`** takes narrowings per service, action and position name,
  only for a service pledge holds a good entry of whose version 2 names that
  position as narrowable; a service named by URL alone (`--service
  host/name=url`) takes none, since pledge has no signed names for it. It
  refuses a pattern that does not compile or breaks Q8's bounds, before it
  asks or issues anything. Its question lists each narrowing beside the
  services and the ceilings, as Q7 settles.
- **`delegations.json`** keeps the narrowings in the delegation's entry, by
  position name, beside the ceilings and the services.
- **The check**, after the service binding and before the ceilings (the
  flowchart's step 2). The name is resolved against the entry pledge holds
  for that host and service at the time of the request; a narrowed name the
  entry no longer marks narrowable refuses the request, so a release of the
  service that renames or moves a position cannot widen a delegation. A
  request outside the narrowing is refused with `parameter-not-delegated`,
  a verdict stored and answered again like `ceiling`, whatever its rating:
  it never reaches the dialog. The record entry names the action and the
  position, not the value. A position the delegation does not narrow is not
  narrowed.
- **Told once.** The first `parameter-not-delegated` under a delegation is
  told to the person once, as `service-not-delegated` is: a holder that got
  its bundle from pledge was told nothing about the narrowing, so unlike
  `service-not-delegated` this refusal is also what a misled agent causes,
  and the words say so.
- **`agents list`** shows the narrowings.
- **The request dialog does not change.** It shows the request whole; a
  request outside the narrowing never reaches it.
- `crates/p-ledge/SPEC.md` section 4 and `doc/approval-connections.md`
  section 3.7 take the new reason.

**pact**: nothing required. It passes the catalogue through
([`pact-passes-the-service-catalogue-through`](pact-passes-the-service-catalogue-through.md)),
anchored patterns included. It may later describe a delegation's narrowing
to the model; that is description, never a check.

**The service** (the mail catalogue): a pattern for each position, from
gc's own grammar for an identifier and an address as the build reads it; the
outer rules in code that a pattern cannot say: one recipient per send, no
`--all`, the runner's checks below.

**Reply.** The recipient of `reply` is the original sender, not a
parameter, so no narrowing could hold it. `mail_reply` takes `to` as a
parameter; the runner checks that it is the sender of the mail replied to
and refuses otherwise. The recipient is then signed in the request, shown in
the dialog, and narrowed like `send`'s.

### What Q6 b rests on

A narrowing, like the ceilings and the service binding, has the standing of
pledge's own store and check on the person's machine. It holds for every
approval pledge makes, asked or automatic. It does not hold for an approval
made without pledge: the signed key holder answers whichever process starts
it, so a program of the operator's account that starts it gets signatures of
the keys that do not ask. **The key holder's allowlist of parents** (decided
above, designed on its own) is what closes that path. Until it is built, an
automatic `mail_send` rests on the agent's sandbox, not on pledge alone, and
the operator does not raise the automatic ceiling for this service (step 9
below). Whether the agent's sandbox lets it start the key holder program
was not looked at.

A copied delegation key is held by the narrowing, since the copy still needs
pledge's approval.

### Rating of the mail catalogue

The tool names follow `check_catalogue`: the action's words joined by `_`.
Each value is the worst case. Q2 and Q3 decide the damage and the exposure.

| Tool | Parameters | Narrowable | Exposure | Damage | Disruption | Result can carry others' text |
|---|---|---|---|---|---|---|
| `mail_inbox` | none | none | `internal` | `none` | `none` | yes |
| `mail_peek` | id | id | `internal` | `none` | `none` | yes |
| `mail_read` | id | id | `internal` | `recoverable` | `none` | yes |
| `mail_mark_read` | id | id | `open` | `recoverable` | `none` | no |
| `mail_send` | to, subject, body | to, subject | `open` | `recoverable` | `brief` | no |
| `mail_reply` | id, to, subject, body | id, to, subject | `open` | `recoverable` | `brief` | no |

- A narrowing names a position, so `to`, `subject` and `id` are positions
  with names. `body` is the trailing optional positions (one paragraph each,
  joined by the service with a blank line) and is not narrowable.
- Every tool is within the highest automatic ceiling a person can set
  (`internal`, `recoverable`, `brief`). With the default automatic ceiling
  (`open`, `none`, `none`) every call is asked.
- **The mail's text in a result is text the service did not write.** City
  agents write it, and it reaches the Mac agent's model. A city agent led
  astray can write text that leads the Mac agent to propose a mail as
  `human`. With an asked send the dialog bounds it (R9); with an automatic
  send the narrowing bounds where it can go, and the record and the
  service's log show it after the fact. The operator decided on 2026-11-30
  that the escaping of such text is enough for now, to be looked at again
  with the agent sandbox.
- **Who may call.** The service performs only for one configured person,
  the operator's login, checked at perform where the caller is verified
  (`a-service-rates-with-the-caller-and-again-before-perform`).
- **The size of a mail.** A parameter is one line of at most 512 bytes
  without control characters, the parameters of a call at most 2000
  characters together (`doc/approval-formats.md`, sections 2 and 3). A
  longer mail is refused, never cut.
- **The runner's checks**: the mailbox is always `human`; before `peek`,
  `read`, `mark-read` and `reply` the runner checks that the message is
  addressed to `human`; `send` passes `--from human`; `reply` checks that
  `to` is the sender of the mail replied to; after `reply` the runner reads
  the new message back and reports `failed` if its sender is not `human`.

### The Mac

The MVP's Mac is the operator's own account with pledge in its Mac form:
the signed key holders and dialog that `config.json` names, keys in the
Secure Enclave, handles in the keychain. The agent runs in the operator's
sandbox, which normally gives it neither the operator's SSH keys nor the
SSH agent socket.

- **Programs identified by code signature are not built**
  (`crates/p-ledge/SPEC.md`, section 11), and an agent calls the same
  `/usr/bin/ssh` as the operator. Today an agent on the Mac reaches the
  guest over SSH only through an exception the operator opened in its
  sandbox for this work. The command service is what lets that exception go.
- **The key holder's parent** is decided (above); the threat table of
  `doc/approvals.md` section 4 and
  [`keys-on-a-mac.md`](../../crates/p-ledge/doc/keys-on-a-mac.md) take it
  with the allowlist's own design. This draft changes neither document.

### What of the approval system comes first

By the stages of `doc/approvals.md`, section 8, for this one use:

| Stage | Part | This use needs it | State on `agent/main` |
|---|---|---|---|
| 1 | calls, requests, approvals, ratings, deadlines, the record | yes | built |
| 2 | the broker `page` | yes: the Mac and the guest are two machines | built; never run on a host |
| 2 | keys in the Secure Enclave, presence check, the dialog window | yes (Q4) | the key holder and the dialog program are built; run once, signed by hand; not in a release's archive or package |
| 2 | the key holder's allowlist of parents | yes, before any automatic send | not built |
| 2 | programs identified by code signature | no for the MVP | not built |
| 3 | persons' certificates from the site CA, `pledge setup` from a site bundle | yes, as the first cut has them | built |
| 3 | R10 at the broker, the group job, renewals | no: the service checks the person itself | not built |
| 4 | the command (U6) | no | not built |
| - | the catalogue's patterns as a check | yes | not built (description only) |
| - | a delegation that narrows parameters (Q6 b) | yes, before any automatic send | not built |

### Scope of the MVP

**Built and used as it is:** the formats and the shared service layer
(`crates/p-act`), the broker (`crates/p-age`), pledge with its broker link,
delegations, service binding, service entries, key holder and dialog
(`crates/p-ledge`), pact with `stdio` and `serve`
(`crates/p-act/doc/pact.md`), the release scripts of `ci/package`.

**Not needed for this use:** `player` and the p-layer guest, probe, R10,
renewals, U6, a second macOS account, programs identified by code
signature.

**In order.** Steps 1 and 2 are the first cut's own work and come first
whatever is decided here. The pieces to build are 3, 4, 5, 7 and 8; the
others are runs and hand checks.

1. The broker host of c-it-work runs: `mvp-install.md` sections 6, 8 and 9,
   and the Mac's pledge connects to it (section 11).
2. On the Mac: pledge with the signed key holder and dialog, run once as
   `crates/p-ledge/doc/first-approval-on-a-mac.md` describes.
3. **p-act: the whole-value pattern check, and the catalogue's patterns as a
   check.** The one function (compile alone, `\A(?:...)\z`, the `regex`
   crate, bounds as parameters until Q8 fixes them); the core checks each
   position's pattern before `arguments_ok` and `rate`; the listing sends it
   anchored; the doc text of `ParamSpec` changes. Check: a pattern that
   matches a part of a value refuses it; a pattern that tries to close its
   group does not compile; probe's tests pass unchanged.
4. **The command service, a new crate, with the mail catalogue.** The
   general part: settings as JSON (which catalogues are on, the city's path,
   the run-as account), the runner entry `<service> run <catalogue> <verb>`,
   the environment it builds, the setup step, a unit and an example settings
   file. The mail catalogue: six tools with their patterns and ratings, the
   argument vectors, the runner's checks, `reply`'s `to`, the parser of gc's
   `--json`. Its check is a run of the runner against a throwaway city with
   real `gc mail`, not a stand-in. Needs 3.
5. **The fundament role at c-it-work** (fundament's repository, agreed
   through the mayor; section "Roll-out" below). Needs 4 for the unit and the
   settings' form.
6. Roll-out on the city guest, the service's check, its entry reaching
   pledge. Then the operator's hand check with the default automatic
   ceiling, each step approved in the window: inbox, peek, read, mark read,
   send to the mayor, reply; one call declined, one left to expire, one
   call from another person's agent refused. After it the operator closes
   the SSH exception in the agent's sandbox.
7. **p-act and the broker: the service entry version 2 and the reason
   `parameter-not-delegated`.** The reader of versions 1 and 2, the
   narrowable names per action, the writer in the service layer, section 13
   of `doc/approval-formats.md`, the closed list and the coarse outcome. The
   broker takes it by rebuilding. Can be built beside 4.
8. **pledge: the narrowing.** `agents start` and its question, the store,
   the check after the service binding, the resolution by name, the told-once
   refusal, `agents list`, `crates/p-ledge/SPEC.md` section 4. Needs 3 and 7,
   and Q7 and Q8.
9. The key holder's allowlist of parents, designed and built on its own
   (`crates/p-ledge`). Then a second hand check with a raised automatic
   ceiling: a send to the mayor passes unasked, a send to another recipient
   is refused with `parameter-not-delegated`, a reply to a sender outside
   the narrowing is refused, a key holder started by another parent signs
   nothing. Until this step the operator does not raise the ceiling for this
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
- The service's account, the unit, the settings rendered as JSON, the TLS
  pair from the site's CA through a `LoadCredential=` drop-in, the root timer
  for the setup step, and one sudo rule from the service's account to the
  city's account for `<service> run mail` and nothing else.
- A reserved port for agents, proposed 8445 beside 8443 and 8444, open from
  the operator's Mac; outbound TLS from the guest to the broker host.
- The operator's person row with the four keys, as the first cut has it.

### Questions to the operator

Each can be decided on its own. Both block step 8 only.

**Q7. How does the person write a narrowing at `pledge agents start`, and
how is it shown?** Options:

1. Two forms, exact values and patterns, written apart and shown apart:
   `--narrow mail_send.to=gastown.mayor` is an exact value;
   `--narrow-pattern 'mail_send.to=gastown\.[a-z-]+'` a pattern in the
   `regex` crate's syntax, shown as written with the words "the whole value
   matches".
2. Patterns only; an exact value is written as an escaped pattern
   (`gastown\.mayor`).
3. As 1, with patterns restricted to a subset of the syntax (literals,
   classes, alternation, bounded repetition; no inline flags, no Unicode
   classes).

Recommendation: 1. Consequence: 1, the common case (one recipient) needs no
pattern and reads as itself, a pattern is visibly a pattern; 2, one form, but
the person reads `gastown\.mayor` and a forgotten `\` widens the narrowing
(`.` holds any character); 3, patterns are easier to read at issuing, at the
cost of a parser of pledge's own beside the engine's and of the openness the
operator asked for. Blocks: step 8.

**Q8. How large may a delegation's pattern be?** Options:

1. Bounds of pledge's own: the pattern's text at most 512 characters,
   printable ASCII (as a catalogue's pattern today,
   `crates/p-act/src/service/catalogue.rs:26`), its compiled form under the
   engine's size limit set to 256 KiB, and at most 16 narrowings per
   delegation.
2. The engine's default limits only.
3. As 1, without the ASCII rule: any text the common rules allow
   (`doc/approval-formats.md`, section 2).

Recommendation: 1. Consequence: 1, a pattern fits the question of `agents
start` and `delegations.json` stays small; a value with a non-ASCII letter is
narrowed by an escape (`\x{e4}`); the numbers are a proposal, not measured;
2, no bound of procession's own on what pledge compiles and keeps per
delegation (the engine's defaults were not read); 3, a pattern may hold
letters that look alike in the dialog, which printable ASCII rules out.
Blocks: step 8.

## Consequences

- The workspace gains a general command service on the city guest, a
  crate, a fundament role, and one sudo rule per catalogue from the
  service's account to the catalogue's account.
- A position's pattern in every catalogue on the shared layer is now a check
  by the core; a service whose pattern was written for a model and not for
  the `regex` crate refuses at its start or refuses values it took before.
  On `agent/main` only probe sets one, and probe's is anchored and the same
  class its code checks.
- With Q2 decided, a mail as `human` can go out unasked under a raised
  ceiling; it is recorded on the Mac under the call's identifier, and the
  service's log carries the same identifier. Before step 9 the ceiling stays
  at its default for this service.
- The service entry gets a version 2; broker, pledge and services take its
  reader together.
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

- Every `gc mail` behaviour above is read from its help text, not run. gc's
  grammar for a message identifier and an address, from which the mail
  catalogue's patterns come, was not read.
- The API's openness is read from `/openapi.json`; only `GET /health` and
  `GET /` were requested. Whether a middleware outside the OpenAPI document
  checks the caller was not read.
- The `regex` crate's linear-time search is taken from its documentation as
  the operator states it; its default size and nesting limits, and the
  compile time of a pattern at Q8's bounds, were not read or measured.
- That `\A(?:<pattern>)\z` after a separate compile admits no pattern that
  escapes the group was reasoned, not tested.
- Whether the agent's sandbox on the Mac lets it start pledge's key holder
  program.
- Whether the city guest on `seven` can reach the c-it-work broker host, or
  be reached from the Mac on a new port.
- The size of the general service: not estimated beyond the first form's
  comparison with `player`'s service part.
