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

**This is the fourth form of the draft.** The operator answered the first
form's six questions, the second form's three and the third form's two (Q7,
Q8) on 2026-12-03 (below). No question of this draft is open. The draft it
waited on, who the key holder answers, is decided and accepted
([`mac-holder-answers-only-an-allowed-caller`](../../crates/p-ledge/adr/mac-holder-answers-only-an-allowed-caller.md),
2026-12-03): only pledge, for good. The grant's digest is decided
([`a-delegations-grant-is-fixed-in-its-certificate`](a-delegations-grant-is-fixed-in-its-certificate.md),
accepted 2026-12-03), with its principle: what pledge lets through is
covered by a signature with the person's key, and a file alone widens
nothing. What waits is under "What still waits" below. The entry's
narrowable positions (step 7) and the listing's anchoring of every catalogue
pattern (step 3) are written out in this form after the builders' questions.
They follow from `doc/approval-formats.md` and the decisions below, and they
add no decision. What gc 1.5.1 hands to bd, what the catalogue's patterns
hold against it, what sudo's log shows of a mail and the runner's own checks
are written in after the builder of step 4 measured them on a throwaway
city; they add no decision either.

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
  their own, not here. Q6 b rests on it (below). **Changed by the operator
  the same day**, on that design: the holder checks the process that
  connects, by its audit token, not its parent; it answers only pledge, for
  good, with no stored list and no extension in a GUI; another program goes
  through pledge's sockets
  ([`mac-holder-answers-only-an-allowed-caller`](../../crates/p-ledge/adr/mac-holder-answers-only-an-allowed-caller.md),
  accepted).
- **Q7, 1. Two forms, written apart and shown apart:** `--narrow` for one
  exact value, `--narrow-pattern` for a pattern (section "How a narrowing is
  written and shown").
- **Q8, 2. A delegation's pattern is bounded only by the engine's standard
  limits**, with no bound of procession's own (section "How large a
  delegation's pattern may be").

## Decision

Proposed. The decisions above stand as decided; what follows from them is
written out here. What still waits is named at the end of this section.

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
  A value is at most 512 bytes (`doc/approval-formats.md`, section 3). A
  delegation's pattern is bounded by the engine's standard limits only (Q8,
  below).
- **Argument vector.** A value that passes is still one element of the
  command's argument vector, never text a shell reads. A pattern narrows
  what reaches the command; it is not what keeps the command safe from its
  arguments.
- **Exact values beside patterns.** The operator's words ("not only to exact
  values") keep exact values. A narrowing of one position is a list of exact
  values and patterns; a value passes if it equals one of the exact values
  or one of the patterns holds it. The person writes and sees the two apart
  (Q7, below).

### How a narrowing is written and shown (Q7, 1)

- **Written.** At `pledge agents start`, `--narrow <tool>.<position>=<value>`
  gives one exact value: a value passes if it is equal to it, byte for byte.
  `--narrow-pattern '<tool>.<position>=<pattern>'` gives a pattern in the
  `regex` crate's syntax, held to the whole value as above. Either may be
  given more than once for one position; the position's narrowing is then
  all of them, and a value passes if one of them holds it.
  `--narrow mail_send.to=gastown.mayor` lets the mayor through and no one
  else; `--narrow-pattern 'mail_send.to=gastown\.[a-z-]+'` any address of
  that form. Where a delegation is for more than one service, a narrowing
  also names its service as `--service` does; the spelling of that is step
  8's and does not change the two forms.
- **Shown.** pledge's question at `agents start` and `agents list` show each
  narrowing by service, tool and position: an exact value as itself, a
  pattern as written with the words "the whole value matches". Neither is
  escaped or rewritten for display.
- **Kept apart.** The store keeps each entry with its form, exact or
  pattern, and so does the grant's canonical form (the digest),
  so that an exact value is never compiled as a pattern (where `.` would
  hold any character).

### How large a delegation's pattern may be (Q8, 2)

The engine's standard limits are those `regex::RegexBuilder::new` applies
when no limit is set, in the versions `Cargo.lock` holds (`regex` 1.13.1,
`regex-automata` 0.4.18, `regex-syntax` 0.8.11), read from their sources on
2026-12-03:

| Limit | Standard value | Source | A pattern past it |
|---|---|---|---|
| Compiled size (`size_limit`): the Thompson NFA, counted repetitions expanded | 10 MiB (`10 * (1 << 20)` bytes) | `regex-1.13.1/src/builders.rs:53` | does not compile |
| Nesting depth of the syntax tree (`nest_limit`) | 250 | `regex-automata-0.4.18/src/util/syntax.rs:173` | does not compile |
| Cache of the lazy DFA (`dfa_size_limit`) | 2 MiB (`2 * (1 << 20)` bytes) | `regex-1.13.1/src/builders.rs:54` | compiles; the cache bounds memory during a search and refuses nothing |
| Length of the pattern's text | none | `regex-1.13.1/src/lib.rs`, section "Untrusted patterns" | not applicable |

- The one function of `p-act` compiles the pattern alone and wrapped in
  `\A(?:...)\z`, both with these limits and no other. The wrapping adds a
  group, so a pattern just under the nesting limit alone can be refused
  wrapped (reasoned, not tested); either refusal refuses the pattern where
  it is given.
- A check is one search of a value of at most 512 bytes. Its worst case is
  `O(m * n)`, `m` the compiled size (at most 10 MiB) and `n` the value's
  length; a compile is worst case `O(m)` (`regex-1.13.1/src/lib.rs`, sections
  "Untrusted patterns" and "Untrusted haystacks"). No pattern makes the
  engine backtrack; a pattern near the size limit can make a compile and a
  search slow, which was not measured.
- **No bound of procession's own on a pattern**: not on the length of its
  text, not on its letters (non-ASCII letters included). `delegations.json`
  is read whole, without a bound on its size
  (`crates/p-ledge/src/delegations.rs:205-214`). pledge keeps and shows a
  pattern as the person wrote it.
- **Two bounds that come from elsewhere**, refused at `agents start` before
  anything is asked:
  - **The whole delegation's size.** `agents start` reaches pledge as one
    line of the control socket, at most 96 KiB on every transport
    (`crates/p-ledge/src/control.rs:36-37`), so the narrowings of one
    delegation were never unbounded. pledge refuses narrowings so large that
    `agents list` could not show the delegation in one page of that socket,
    about 80 KiB with its groups and services (`narrowings-too-large`). That
    is the transport's bound on a delegation, not a bound on a pattern
    beside the engine's.
  - **Text that cannot be shown as it is.** A value or pattern holding a
    control character, a bidirectional mark, or a line or paragraph
    separator is refused. The question and `agents list` show a narrowing as
    written, never escaped (Q7, above), and the person's signature is over a
    question that shows what it grants
    ([`a-delegations-grant-is-fixed-in-its-certificate`](a-delegations-grant-is-fixed-in-its-certificate.md),
    "The principle"); a raw bidirectional mark reorders what is shown and a
    raw separator can show a line that is no narrowing. What a narrowing can
    hold is unchanged: a pattern names any such character by an escape.
- A catalogue's pattern keeps its own bound: 506 characters as written,
  which the listing says anchored in at most 512
  (`MAX_CATALOGUE_PATTERN_CHARS`,
  `crates/p-act/src/service/catalogue.rs:36`); Q8 is about a delegation's
  pattern and leaves it as it is.
- What Q8 2 leaves open: a pattern can hold letters that look alike in
  pledge's question. The person writes the pattern, so this misleads a
  person who gives a pattern they did not read, such as one an agent
  proposed.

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
  description only changes with it. The listing gives the model every
  catalogue pattern anchored, `^(?:<pattern>)$`, a position's pattern and
  `ToolSpec::param_pattern` alike, since a JSON Schema `pattern` matches a
  part; for the model it stays description. Probe's pattern is already
  anchored and is the class its own code checks, so probe's behaviour does
  not change; the two golden files of its listing
  (`crates/p-robe/tests/golden/tools-list.txt`,
  `tools-list.test-verbs.txt`) take the anchored form.
- **The service entry's narrowable positions** (`doc/approval-formats.md`,
  section 13): an optional member `narrowable`, per action the names of the
  positions a delegation may narrow and the place each name gives, signed
  with the entry. pledge needs them to turn `to` into a position. **The
  entry stays at `v` 1, in `service-v1@procession`**: it is a form of stage
  3, which is not declared done, and until then a change keeps `v` at 1
  (`doc/approval-formats.md`, section 1, "The freeze"). The member is
  written only by a service that has a narrowable position and is never
  empty, so every other service's entry stays byte for byte as it is and a
  broker of today reads it. A reader of today refuses an entry that carries
  the member, since it refuses a member it does not know
  (`crates/p-act/src/service_entry.rs:201`, `crates/p-act/src/object.rs:178`):
  the broker, pledge and the command service take the reader with one
  release. Keys and bounds:
  - **Shape**: `{"mail send":{"to":0,"subject":1}}`, an object from the
    action to an object from a position's name to its place. The formats
    use no `null` (an absent member is left out, sections 10 and 12), and
    the rule against a repeated member already makes the names of an
    action unique; the reader adds that no two names give one place.
  - **The action's key** is the action as a call names it (`mail send`),
    not the tool's name: the call, pledge's check and the grant's digest
    all speak the action's words. `--narrow mail_send.to=...`
    reaches the key by reading `_` as a space, which is exact, since an
    action word holds no `_` (section 3) and neither a tool's nor a
    position's name holds a `.`.
  - **Bounds**: an action of the action grammar and at most 64 characters,
    the tool name's bound (`crates/p-act/src/service/catalogue.rs:24`); a
    name of the position-name grammar `[a-z][a-z0-9_]{0,31}`
    (`crates/p-act/src/text.rs:28-36`); a place an integer from 0 to 63;
    no empty object at either level. The document's bound of 4 KiB
    (`crates/p-act/src/service_entry.rs:25`) stays and holds the mail's few
    names. The writer takes names and places from the catalogue's
    `ParamSpec`.
  - The call and the request do not change: parameters stay a list of
    strings.
- **The reason `parameter-not-delegated`** in pledge's closed list
  (`crates/p-act/src/exchange.rs:85`) and in the coarse outcome the agent
  learns, as `refused/not-allowed` like `service-not-delegated`
  (`crates/p-act/src/service/outcome.rs:141`). A reader that does not know
  it reads `unknown`.

**The broker** (`crates/p-age`): it reads and verifies entries with the same
function, so it takes the reader of `narrowable` with its next release. It does
not learn the narrowing of a delegation, as it does not learn the service
binding.

**pledge** (`crates/p-ledge`):

- **`agents start`** takes narrowings per service, action and position name,
  only for a service pledge holds a good entry of whose `narrowable` names
  that position; a service named by URL alone (`--service
  host/name=url`) takes none, since pledge has no signed names for it. It
  refuses a pattern that does not compile under the engine's standard limits
  (Q8), before it asks or issues anything. Its question lists each narrowing
  beside the services and the ceilings, in the two forms of Q7.
- **`delegations.json`** keeps the narrowings in the delegation's entry, by
  position name and with their form, beside the ceilings and the services.
  Where a narrowing is held may change with the operator's answer on the key
  holder (below).
- **The check**, after the service binding and before the ceilings (the
  flowchart's step 2). The name is resolved against the entry pledge holds
  for that host and service at the time of the request, and only by one
  pledge verified since it started: the places `services.json` holds are not
  signed by anyone, so a written place would move a narrowing to another
  parameter (`crates/p-ledge/adr/pledge-state-files-against-a-file-alone-widens-nothing.md`,
  "The narrowable places in `services.json`"). If the entry no longer marks
  any one of the names the delegation narrows for that service, **every call
  of that service** is refused, not only calls of the narrowed action: a
  release that renames the action would otherwise leave the renamed action's
  calls unnarrowed, so only this reading keeps a release from widening a
  delegation. A call of a narrowed action without a value at a narrowed
  position is refused as one outside the narrowing. With no good entry of the
  service (or none verified since pledge started) the name cannot be placed:
  `unavailable`, not stored, as when pledge's own data cannot decide. A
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
the keys that do not ask. **The key holder answering only pledge** (decided
above, designed on its own) is what closes that path. Until it and the
grant's digest (below) are built, an
automatic `mail_send` rests on the agent's sandbox, not on pledge alone, and
the operator does not raise the automatic ceiling for this service (step 9
below). Whether the agent's sandbox lets it start the key holder program
was not looked at.

A copied delegation key is held by the narrowing, since the copy still needs
pledge's approval.

The key holder's check closes the path around pledge. The path through it, a program
that writes `delegations.json` so that pledge itself signs more, is closed by
the accepted
[`a-delegations-grant-is-fixed-in-its-certificate`](a-delegations-grant-is-fixed-in-its-certificate.md):
a digest of the grant, narrowings included, in the agent's certificate,
which the person's delegation key signs at issuing. Its principle binds this
draft: what pledge lets through is covered by a signature with the person's
key, and a file alone widens nothing. The key holder's check is decided
and accepted; steps 8 and 9 no longer wait on an answer.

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
  The runner refuses to run as root or as another account than the
  catalogue's, and holds every parameter to the catalogue itself (number,
  length, pattern, no control or bidirectional character) without relying on
  the service. It starts gc with no standard input and with `HOME`, `PATH`
  and `GC_DISABLE_USAGE_METRICS=1` only; `HOME` is a site value of the
  catalogue (`catalogues.mail.home`), since gc needs it.
- **What a write answers.** `mail_send` and `mail_reply` answer with the new
  message's identifier only. The catalogue has the six tools above and no
  status verb.

### What gc 1.5.1 hands to bd, and what the patterns hold

Measured by the builder of step 4 on a throwaway city with gc 1.5.1 and a bd
store, never the workspace's city, on 2026-12-03:

- gc hands a mail's subject to `bd create` as a word of its own, and bd reads
  a subject that begins with `-` as a flag: `--title=...` replaced the title;
  `--priority=0`, `-p0`, `--help`, `-`, `--` and `-x y` made the command fail.
  A subject `a subject --priority=0` arrived as written, so the subject is one
  word, not text a shell splits.
- gc hands the body to bd as an option's value: a body `--priority=0`,
  `--notify` or `@/etc/hostname` arrived as written. A body that is `-` alone
  is read by bd as standard input.
- gc takes a subject and a body only as arguments (`-s`, `-m`, or the
  positional `<body>` of `send`; `gc mail send --help` and `gc mail reply
  --help`), never from a file or standard input.

What holds:

- **Between the runner and gc no pattern is needed.** Every value is bound
  to its option (`--to=`, `--subject=`, `--message=`) or stands after `--`,
  so gc's own parsing reads no value as a flag.
- **The subject's pattern, `[^\s-].*`, keeps the command safe; it does not
  only narrow it.** It refuses a subject that begins with `-` or with white
  space (`\s` of the `regex` crate is Unicode's White_Space). The subject is
  the one position where a pattern carries the command's safety, the
  exception to the rule "Argument vector" above, and the catalogue's code and
  `SPEC.md` say so.
- **A paragraph's pattern, `.*[^\s-].*`,** refuses a paragraph of white space
  and `-` only. Each paragraph is a line, so the body as a whole is never `-`
  alone; the runner starts gc with no standard input as well.
- **The identifier and the address** begin with a letter or digit by their
  patterns, so neither is read as a flag wherever gc puts it. Whether gc
  hands them to bd as words of their own was not measured and does not
  change this.
- **A narrowing cannot widen it.** pledge checks a delegation's narrowing
  first, and the core checks the catalogue's pattern after it, whatever the
  narrowing admits.

What no pattern closes:

- **A release of gc.** The bound is fitted to how gc 1.5.1 calls bd. A gc that
  hands the body, or another value, to bd as a word of its own would let a
  value that begins with `-` be read as a flag; the paragraph's pattern admits
  a leading `-` on purpose (a list item). The service's city check, which runs
  the runner against real `gc mail`, is what shows it, and it runs again with
  a new gc before the service uses it.
- **gc's resolution of an address.** gc resolves `to` when it sends and may
  deliver under the recipient's canonical name. A pattern or a narrowing holds
  the address as written, not whom gc resolves it to; who stands behind an
  alias is the city's configuration.

### What sudo's log shows of a mail

sudo logs the command line, the runner's parameters included, so the subject
and body of each mail sent or replied stand in the guest's sudo log, under
the service's account. The process list shows them to every local account
while the runner and gc run, and gc's call of bd shows them again.

This is a consequence of Q1b 1, recorded, not a reason to pass subject and
body another way:

- The process list cannot be closed by the service: gc takes subject and body
  only as arguments and hands them to bd as arguments. Passing the parameters
  to the runner on standard input would take them out of sudo's log only.
- Those who read them there learn nothing they cannot read already: every
  agent of the city reads the store, root reads both, and by its own
  description the supervisor's API serves the mail to any process on the
  guest (Context).
- The project keeps sudo's log of an approved run on purpose: probe refuses
  `run command` because the detour would hide the command from that log
  (`crates/p-robe/SPEC.md`). Here it is the guest's record of what went out
  as `human`, beside the service's log.

What it leaves open: the log keeps a mail's text as long as the site keeps
its auth log, and the text reaches any host the site forwards that log to.
The fundament role (step 5) says whether c-it-work forwards it.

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
- **Who the key holder answers** is decided (above);
  [`keys-on-a-mac.md`](../../crates/p-ledge/doc/keys-on-a-mac.md) takes it
  in its attack table (row 16). This draft changes neither that page nor
  the threat table of `doc/approvals.md` section 4.

### What of the approval system comes first

By the stages of `doc/approvals.md`, section 8, for this one use:

| Stage | Part | This use needs it | State on `agent/main` |
|---|---|---|---|
| 1 | calls, requests, approvals, ratings, deadlines, the record | yes | built |
| 2 | the broker `page` | yes: the Mac and the guest are two machines | built; never run on a host |
| 2 | keys in the Secure Enclave, presence check, the dialog window | yes (Q4) | the key holder and the dialog program are built; run once, signed by hand; not in a release's archive or package |
| 2 | the key holder answers only pledge, by the audit token of each message, checked by XPC | yes, before any automatic send | not built (a check over a socket is built and does not hold against `exec`) |
| 2 | programs identified by code signature | no for the MVP | not built |
| 3 | persons' certificates from the site CA, `pledge setup` from a site bundle | yes, as the first cut has them | built |
| 3 | R10 at the broker, the group job, renewals | no: the service checks the person itself | not built |
| 4 | the command (U6) | no | not built |
| - | the catalogue's patterns as a check | yes | not built (description only) |
| - | a delegation that narrows parameters (Q6 b) | yes, before any automatic send | built in pledge; not run on a Mac or a host |
| - | the grant fixed by a digest in the agent's certificate | yes, before any automatic send | built, narrowings included; not run on a Mac or a host |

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
   position's pattern before `arguments_ok` and `rate`; the listing sends
   every catalogue pattern anchored, `param_pattern` included; the doc text
   of `ParamSpec` changes. Check: a pattern that matches a part of a value
   refuses it; a pattern that tries to close its group does not compile;
   probe's checks of values pass unchanged, and only the two golden files
   of its listing change, by the anchoring.
4. **The command service, a new crate, with the mail catalogue.** The
   general part: settings as JSON (which catalogues are on, the city's path,
   the run-as account and its home), the runner entry `<service> run <catalogue> <verb>`,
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
7. **p-act and the broker: the service entry's member `narrowable` and the
   reason `parameter-not-delegated`.** The reader with and without the
   member, the writer in the service layer, section 13
   of `doc/approval-formats.md`, the closed list and the coarse outcome. The
   broker takes it by rebuilding. Can be built beside 4. Landed without the
   certificate's change, which follows as its own two pieces:
   - **p-act: the extension `grant@procession`.** Section 3.1 of
     `doc/approval-formats.md` (the extension, the grant's canonical bytes,
     narrowings included), p-act's reader. The broker, every service and
     `pact` take it by rebuilding, before any pledge issues such a
     certificate. Waits on nothing.
   - **pledge: the grant's digest.** The salt and the extension at issuing,
     the check at each request, the told-once refusal `unavailable`, the mark
     in `agents list`, `crates/p-ledge/SPEC.md` section 4. Needs the piece
     before; it does not need the key holder's check of its caller.
8. **pledge: the narrowing.** `agents start` and its question, the store,
   the check after the service binding, the resolution by name, the told-once
   refusal, `agents list`, `crates/p-ledge/SPEC.md` section 4; the
   narrowings go into the grant's bytes. Needs 3, 7 and the grant's digest.
9. **The key holder answers only pledge** (`crates/p-ledge`, as
   [`mac-holder-answers-only-an-allowed-caller`](../../crates/p-ledge/adr/mac-holder-answers-only-an-allowed-caller.md)
   decides, over XPC as the operator decided on 2026-12-03 and
   [`mac-holder-binds-each-request-to-pledge`](../../crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md)
   works out), and the operator's hand test of it: a tool that sends a
   request and becomes the signed one by `exec` is refused. Then a second hand check
   with a raised automatic ceiling: a send to the mayor passes unasked, a
   send to another recipient is refused with `parameter-not-delegated`, a
   reply to a sender outside the narrowing is refused, a key holder reached
   by another program signs nothing; then the entry's automatic ceiling or narrowing is edited in
   `delegations.json` and pledge started again, and the next send is refused
   `unavailable` and pledge says once that the entry was changed. Until this step the operator does not raise the ceiling for this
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

### What still waits

Q7 and Q8 are decided (above); no question of this draft is open to the
operator, and nothing it rests on is open:

- **Who the key holder answers**,
  [`mac-holder-answers-only-an-allowed-caller`](../../crates/p-ledge/adr/mac-holder-answers-only-an-allowed-caller.md),
  is accepted (2026-12-03): only pledge, by the audit token of the process
  that connects. Its path through pledge, `delegations.json`, is closed by
  the grant's digest. Step 9 builds it; step 8 does not wait on it.

The grant's digest,
[`a-delegations-grant-is-fixed-in-its-certificate`](a-delegations-grant-is-fixed-in-its-certificate.md),
is accepted (2026-12-03); its two pieces under step 7 wait on no answer.

**A narrowed name placed only by a verified entry** (section "What changes,
by party", pledge, "The check") is a piece of pledge that follows from the
grant's principle and waits on no answer. The hand check of a raised
automatic ceiling with a narrowing waits on it: until it is built, a writer
of `services.json` alone moves a narrowing to another parameter.

Steps 3, 4 and 7 wait on nothing; steps 8 and 9 wait on no answer, only on
the pieces each names. Q7 and Q8 change none of them: Q7 is
pledge's (step 8), and the bounds step 3 leaves as parameters are the
engine's standard ones.

## Consequences

- The workspace gains a general command service on the city guest, a
  crate, a fundament role, and one sudo rule per catalogue from the
  service's account to the catalogue's account.
- A position's pattern in every catalogue on the shared layer is now a check
  by the core; a service whose pattern was written for a model and not for
  the `regex` crate refuses at its start or refuses values it took before.
  On `agent/main` probe sets a `param_pattern`, and p-layer's service sets
  position patterns (its change tools, `crates/p-layer/src/service/change.rs`)
  and a `param_pattern` (its threads, `crates/p-layer/src/service/mod.rs`);
  each is anchored, and probe's is the same class its code checks.
- With Q2 decided, a mail as `human` can go out unasked under a raised
  ceiling; it is recorded on the Mac under the call's identifier, and the
  service's log carries the same identifier. Before step 9 the ceiling stays
  at its default for this service.
- The service entry gets an optional member `narrowable` at `v` 1; broker,
  pledge and the command service take its reader together, and an entry
  without it is unchanged.
- The service's safety from bd's flags rests on how gc calls bd; a gc
  upgrade on the city guest is followed by the service's city check against
  the new gc.
- A mail's subject and body stand in the guest's sudo log and, while it
  runs, in its process list.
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
- gc 1.5.1 hands a subject to `bd create` as a word of its own, so a subject
  that begins with `-` is read by bd as a flag for every agent of the city
  that runs `gc mail send -s` or `gc mail reply -s`, not only for this
  service. That is gc's to change.

### Not verified

- Every `gc mail` behaviour above is read from its help text, not run. gc's
  grammar for a message identifier and an address, from which the mail
  catalogue's patterns come, was not read.
- The API's openness is read from `/openapi.json`; only `GET /health` and
  `GET /` were requested. Whether a middleware outside the OpenAPI document
  checks the caller was not read.
- The `regex` crate's standard limits are read from its sources (section
  "How large a delegation's pattern may be"); its linear-time search is
  taken from its documentation. The compile time, memory and search time of
  a pattern near the 10 MiB size limit were not measured.
- That `\A(?:<pattern>)\z` after a separate compile admits no pattern that
  escapes the group was reasoned, not tested.
- Whether the agent's sandbox on the Mac lets it start pledge's key holder
  program.
- Whether the city guest on `seven` can reach the c-it-work broker host, or
  be reached from the Mac on a new port.
- The size of the general service: not estimated beyond the first form's
  comparison with `player`'s service part.
- That no reader of the service entry runs outside this workspace, on which
  keeping `v` at 1 rests, is taken from "Nothing of it has run on a host"
  above; no host was looked at.
- That gc calls bd without a shell: gc's source was not read, and no subject
  with `'`, `$(` or a backquote was sent. A subject with spaces arrived as
  one word.
- Whether gc trims a subject's leading white space; the pattern refuses it
  either way.
- Whether c-it-work forwards the auth log off the host.
- Whether p-layer's patterns compile under the `regex` crate, and whether a
  document over 4 KiB stops a service at its start, were not checked.
