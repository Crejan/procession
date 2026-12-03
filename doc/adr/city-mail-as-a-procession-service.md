---
id: city-mail-as-a-procession-service
title: The city mail as a procession service, and the MVP that carries it
date: 2026-12-03
status: proposed
---
# The city mail as a procession service, and the MVP that carries it

## Context

The operator wants an agent outside the city, on their Mac, to read and
write the city's mail as `human`: list the inbox, peek, read, mark read,
send and reply. The agent signs each call with `pact`, the operator approves
it in `pledge`, and a service in the city guest runs `gc mail`. After the
decision comes an MVP that completes exactly the mechanisms this use needs,
end to end, on the first cut of [`mvp-install.md`](../mvp-install.md).

What the city mail is (gc 1.5.1, read from `gc mail --help` and the help
of each subcommand on 2026-12-03):

- Mail is beads of type `message` in the city's bead store. The store is
  owned by the city's account, mode 0700; every agent of the city runs
  under that one account.
- `inbox [session]`, `peek <id>`, `read <id>` (marks read), `mark-read <id>`,
  `send <to> -s -m` and `reply <id> -s -m`, each with `--json`. `send` takes
  `--from`; `reply` has no `--from` and takes its sender from
  `$GC_SESSION_ID`, `$GC_ALIAS` or `$GC_AGENT`, else `human`. `send --all`
  broadcasts; `--notify` asks for a wake of the recipient.
- **Nothing in gc ties `human` to the operator.** Any process under the
  city's account can send as `human` with `--from human`. A mail from
  `human` is the operator's word to the city by convention, not by any
  check. What this ADR adds is an approved path from the Mac; it does not
  make `human` unforgeable inside the city. That is gc's to change, not
  procession's (a point for the mayor, below).

What the approval system gives (`doc/approvals.md`): a call is approved by
its person's own machine (R1), rated by the service on three scales (R4),
good for one request (R5), shown whole or refused (R9), and recorded on the
person's machine (R12). R2 requires that the agent runs in a sandbox
without its person's account, keys or shell; without it, R1 "means
nothing: an agent that runs as its person needs nobody's approval".

What the first cut is (`doc/mvp-install.md`, sections 1 and 15): `page` on a
broker guest, `player` and its service on a second guest, `pledge` and
`pact` on the person's Mac. Nothing of it has run on a host: no unit was
started, no TLS connection tried, the shared service layer never ran on
Linux, the Mac archive and package never ran for a release.

The four branches the operator named were read by patch identity against
`origin/agent/main`. Every commit of `agent/sign-mac` is on `agent/main`.
Of `agent/holder-protocol`, `agent/swift-holder` and `agent/mac-dialog`,
each commit is on `agent/main` either by patch identity or as a later
commit of the same subject (the holder interface, the Swift holder's
signer and store, the tags of the key holder). They hold no unfinished
work this MVP must take up; the open work on these parts is what
`mvp-install.md` and `crates/p-ledge/doc/first-approval-on-a-mac.md` name
as not run. The content of the three later commits was not compared line
by line with their branch versions.

## Decision

Proposed, nothing decided: the options and a recommendation for each
question, then the questions to the operator.

### Options for the service

```mermaid
flowchart LR
  subgraph mac["operator's Mac"]
    model["agent's model"] -- "MCP, stdio" --> pact["pact"]
    pledge["pledge, key holder, dialog"]
  end
  subgraph b["broker guest"]
    page["page"]
  end
  subgraph g["city guest"]
    svc["post serve (post-svc)"] -- "sudo, fixed verbs" --> run["post mail VERB (city account)"]
    run -- "argv, no shell" --> gc["gc mail"]
  end
  pact -- "TLS, signed call" --> svc
  svc -- "TLS, request" --> page
  pledge -- "TLS" --> page
```

The diagram shows option B.

#### A. New verbs in probe

`probe mail inbox`, `probe mail send` and so on, in probe's verb table.

- Protects: one service per host, one certificate, one entry.
- Costs: probe's scope is one host's diagnostics, and its verbs are calls
  into this workspace's tools (`crates/p-robe/SPEC.md`, Scope and Verbs);
  the city's mail is neither. Probe's dispatcher is also the person's way
  in by sudo, so the site's sudo rule for persons would carry mail verbs
  nobody needs there. Its verbs run by sudo as root; mail needs the city's
  account, a second privilege in one table. Probe is not in the first cut:
  its stage 1 gate is a hand check of its own, not yet run.

#### B. A service of its own (recommended)

A crate with the working name `p-ost`, binary `post`, built on the shared
service layer (`p_act::service`) as `player service` is:

- `post serve` under an account of its own (`post-svc`): the MCP listener,
  rating, request, approval and clearance, the record, all from the shared
  layer. It never reads the city's store.
- `post mail <verb>`, a runner reached only through one sudo rule from
  `post-svc` to the city's account. It runs `gc mail` by absolute path,
  as an argument vector, with `--city` fixed, `--json`, and an environment
  it builds itself (no `GC_*` variable from outside). The mailbox is always
  `human`, never a parameter. Before `peek`, `read`, `mark-read` and
  `reply` it checks that the message is addressed to `human` and refuses
  otherwise: `gc mail peek <id>` takes any message's identifier.
  `send` passes `--from human`; after `reply` it reads the new message back
  and reports `failed` if its sender is not `human`. No `--all`.
- `post setup`, the shared layer's certificate step, as for `player`.

- Protects: the service's account cannot read or write the city's store
  except through six fixed verbs; a city agent cannot read the service's
  key, which it could if the service ran under the city's account. Probe
  and the city stay apart.
- Costs: a crate (the service part of `player` is about 1150 lines over the
  shared layer, `crates/p-layer/src/service/`), a unit, a settings file, a
  sudo rule, and a role in fundament.

#### C. Another way

- **C1. gc's own remote interface** (`gc --city-url`, the supervisor's
  API). No procession part at all. Costs: no approval per call, which is
  what was asked; how the supervisor authenticates a remote client was not
  read.
- **C2. An SSH key for the agent with a forced command** on the guest.
  Ruled out by the design: a login for an agent is not a use case, now or
  later (`doc/approvals.md`, section 2).

Neither gives the operator's approval per call.

### Rating of the calls

The tool names follow `check_catalogue`: the action's words joined by `_`.
The proposal, each value the worst case:

| Tool | Parameters | Exposure | Damage | Disruption | Result can carry others' text |
|---|---|---|---|---|---|
| `mail_inbox` | none | `internal` | `none` | `none` | yes |
| `mail_peek` | id | `internal` | `none` | `none` | yes |
| `mail_read` | id | `internal` | `recoverable` | `none` | yes |
| `mail_mark_read` | id | `open` | `recoverable` | `none` | no |
| `mail_send` | to, subject, body | `open` | `lasting` | `brief` | no |
| `mail_reply` | id, subject, body | `open` | `lasting` | `brief` | no |

- **Reading** is `internal`: the city's mail says how the projects and the
  site are set up and what runs. Not `secret`: the workspace rules forbid an
  agent to print a secret, so a secret in a mail is a fault elsewhere. With
  the proposed default automatic ceiling (`open`, `none`, `none`) every read
  is asked; a delegation whose automatic ceiling the operator raises to
  `internal` and `recoverable` lets reading run unasked for that delegation
  (8 hours by default). Marking read is `recoverable` because
  `mark-unread` undoes it.
- **Writing as `human`** is rated `lasting`, the top of the damage scale,
  because the city acts on the operator's word and what it does cannot be
  called back once read. The top of a scale is never automatic
  (`doc/approvals.md`, R4): every send and reply is asked, with a presence
  check, whatever ceiling a delegation carries. `brief` for disruption: a
  mail can redirect running work.
- **The mail's text in a result is text the service did not write.**
  City agents write it, and it reaches the Mac agent's model. A city agent
  led astray can write text that leads the Mac agent to propose a mail as
  `human`. What bounds that is the dialog: pledge shows the whole mail it
  will send, as it will be sent (R9), and the operator reads it before the
  touch. The operator decided on 2026-11-30 that the escaping of such text
  is enough for now, to be looked at again with the agent sandbox.
- **Who may call.** The service performs only for one configured person,
  the operator's login, checked at perform where the caller is verified
  (`a-service-rates-with-the-caller-and-again-before-perform`). It grants
  nothing by groups, so it does not wait for R10 at the broker (stage 3).
  This matters at c-it-work, where other persons' agents exist: without
  the check, another person's own approval would send a mail as `human`.
- **The size of a mail.** A parameter is one line of at most 512 bytes
  without control characters, the parameters of a call at most 2000
  characters together (`doc/approval-formats.md`, sections 2 and 3;
  `doc/approvals.md`, section 7). So `body` is a list: each element one
  paragraph, at most 512 bytes, the service joins them with a blank line,
  and the whole call stays under 2000 characters. A longer mail is refused,
  never cut. Raising those limits changes the formats for every service and
  is not proposed here.

### What of the approval system comes first

By the stages of `doc/approvals.md`, section 8, for this one use:

| Stage | Part | This use needs it | State on `agent/main` |
|---|---|---|---|
| 1 | calls, requests, approvals, ratings, deadlines, the record | yes | built |
| 2 | the broker `page` | yes: the Mac and the guest are two machines | built; never run on a host |
| 2 | keys in the Secure Enclave, presence check, the dialog window | yes (question 4) | the key holder and the dialog program are built; run once, signed by hand; not in a release's archive or package; their release identifiers not fixed |
| 2 | the sandbox of R2 on the Mac | yes (question 4) | not designed; `crates/p-act/doc/pact-in-a-sandbox.md` says what "apart" means |
| 3 | persons' certificates from the site CA, `pledge setup` from a site bundle | yes, as the first cut has them | built |
| 3 | R10 at the broker, the group job, renewals | no: the service checks the person itself | not built |
| 4 | the command (U6) | no | not built |

**Why the sandbox question decides.** If the agent runs as the operator's
macOS user, two things void the approval. With keys in files (pledge
without `key_holder`) the agent can read the approval keys and sign its own
approvals. And whatever reaches the city guest under the operator's login
(an SSH key for the guest in a file, or loaded in an SSH agent the agent's
processes can use) reaches `gc mail --from human` without any approval.
Whether the operator's Mac has such a key reachable for an agent was not
looked at.

### Scope of the MVP

**Built and used as it is:** the formats and the shared service layer
(`crates/p-act`), the broker (`crates/p-age`), pledge with its broker link,
delegations, service entries, key holder and dialog (`crates/p-ledge`),
pact with `stdio` and `serve` (`crates/p-act/doc/pact.md`), the release
scripts of `ci/package`.

**Missing:** the service `post` (option B); the Mac agent's separation
(question 4); a first run of everything section 15 of `mvp-install.md`
lists as not verified that this path crosses; a role for `post` in
fundament.

**Not needed for this use:** `player` and the p-layer guest, probe, R10,
renewals, U6. The shared layer will first run on Linux with whichever
service comes first.

**In order:**

1. The operator decides this ADR's questions.
2. The broker guest of the first cut runs: `mvp-install.md` sections 6, 8
   and 9 (TLS pairs, the smoke step, the broker in order), and the Mac's
   pledge connects to it (section 11). This is the first cut's own work and
   comes first whatever is decided here.
3. On the Mac: pledge with the signed key holder and dialog, run once as
   `crates/p-ledge/doc/first-approval-on-a-mac.md` describes, and the
   separation of question 4.
4. `post` is built: the catalogue and ratings above, the runner with its
   checks, `post setup`, a unit and an example settings file. Its check is a
   run of the runner against a throwaway city with real `gc mail`, not a
   stand-in.
5. Roll-out on the city guest (below), then `post check` and the service's
   entry reaching pledge.
6. The operator's hand check, each step approved in the window: inbox,
   peek, read, mark read, send to the mayor, reply; one call declined, one
   left to expire, one send to a recipient outside the list refused, one
   call from another person's agent refused.

### Roll-out at c-it-work

What `post` needs from fundament, by analogy with `player`'s role
(`mvp-install.md`, sections 2 and 10); each is to be agreed there through
the mayor:

- The city guest as a host of the c-it-work site, with its SSH host key, so
  that `post setup` can certify the service's key and pledge can verify the
  entry (question 5).
- A binding for the service `post` on that host, with the required `groups`
  parameter (`doc/approvals.md`, section 10).
- The account `post-svc`, the unit, the settings rendered as JSON, the TLS
  pair from the site's CA through a `LoadCredential=` drop-in, the root timer
  for `post setup`, and one sudo rule from `post-svc` to the city's account
  for `/usr/local/bin/post mail` and nothing else.
- A reserved port for agents, proposed 8445 beside 8443 and 8444, open from
  the operator's Mac; outbound TLS from the guest to the broker.
- The operator's person row with the four keys, as the first cut has it.

### Questions to the operator

Each can be decided on its own.

**Q1. Which service carries the mail?** Options: A, new verbs in probe;
B, a service of its own (`post`); C, gc's remote interface without
approval. Recommendation: B. Consequence: B costs a crate and a fundament
role and keeps probe and the city apart; A widens probe's scope and its
sudo rule; C gives no approval per call. Blocks: everything after step 1.

**Q2. Is writing as `human` always asked?** Options: a, `lasting`, so
every send and reply is asked with a touch whatever the ceilings; b,
`recoverable`, so a delegation whose automatic ceiling allows it sends
unasked. Recommendation: a, since a mail from `human` is the operator's word
and a misled agent's mail would go out unread. Consequence: a, one touch
per mail; b, mails the operator never saw. Blocks: the catalogue.

**Q3. Is reading `internal` or `secret`?** Options: a, `internal`, so
reading can be made automatic per delegation; b, `secret`, so every read is
asked. Recommendation: a. Consequence: a, a delegation with a raised
ceiling reads all of `human`'s mail unasked for its lifetime; b, one touch
per inbox listing. Blocks: the catalogue.

**Q4. How is the Mac agent kept from the operator's keys and login?**
Options: a, a macOS account of its own for the agent, without the
operator's SSH keys or home, with pledge's keys in the Secure Enclave;
b, the operator's own account, with pledge's key holder and the operator's
SSH keys for the guest only in pledge's SSH agent under a rule per program
that the agent's processes do not meet; c, the operator's own account as it
is, a trial that protects nothing. Recommendation: a for the MVP.
Consequence: a, a second account on the Mac, its MCP client configured
there; b, depends on pledge telling the agent's `ssh` from the operator's,
not checked on a Mac; c, every approval can be bypassed. Blocks: step 3.

**Q5. Where does the city guest sit for the broker?** Options: a, a host of
the c-it-work site, with the first cut's broker; b, a site of its own for
the city, with its own broker. Recommendation: a, if the guest on `seven`
can be in c-it-work's site model; whether it can is fundament's answer.
Consequence: a, one broker, one roll-out, the guest reachable from the
broker's network; b, a second broker and site CA. Blocks: step 5.

**Q6. Which recipients may the operator's agent write to?** Options: a, a
list in the service's settings, first only `gastown.mayor`; b, any address
`gc mail` takes. Recommendation: a, since the workspace rules route the
operator's word through the mayor, and replies to the mayor's mail go to
the mayor anyway. Consequence: a, a new recipient is a settings change and a
restart; b, the agent can address any polecat as `human`. Blocks: the
catalogue.

## Consequences

- With option B the workspace gains a service on the city guest, a crate,
  a fundament role, and a sudo rule from `post-svc` to the city's account:
  taking over `post-svc` is sending six kinds of mail as `human`, no more.
- Every mail the operator's agent sends as `human` is asked and recorded on
  the Mac under the call's identifier; the service's log carries the same
  identifier.
- The first cut's broker and the Mac's key holder and dialog are on this
  MVP's path and get their first run with it, unless the first cut runs
  them first.

### For the mayor, not the operator

- `gc mail send --from human` is open to every agent of the city. A mail
  that only the approved path can send as `human` needs a change in gc;
  until then the operator's approval record and the service's log, both
  under the call's identifier, tell an approved mail from another after
  the fact.

### Not verified

- Every `gc mail` behaviour above is read from its help text, not run:
  that `inbox human --json` lists `human`'s mail, that `peek` accepts a
  message of another recipient, that `reply` takes its sender from the
  environment.
- How gc's supervisor authenticates a remote client (option C1).
- Whether the operator's Mac holds an SSH key that reaches the city guest
  and that an agent's process could use.
- Whether the city guest on `seven` can reach the c-it-work broker, or be
  reached from the Mac on a new port.
- The size of `post`: estimated from `player`'s service part, not measured
  on a build.
- The three later commits on `agent/main` that stand for the branch
  commits without patch identity, line by line.
