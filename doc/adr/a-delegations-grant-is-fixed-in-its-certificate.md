---
id: a-delegations-grant-is-fixed-in-its-certificate
title: What pledge lets through is covered by a signature with the person's key, and a file alone widens nothing; a delegation's grant is fixed by a digest in the agent's certificate
date: 2026-12-03
status: accepted
---

# What pledge lets through is covered by a signature with the person's key, and a file alone widens nothing; a delegation's grant is fixed by a digest in the agent's certificate

## Context

What pledge lets through under a delegation is decided by what it keeps
about it: the two ceilings, the services it is for and, with the city mail's
Q6 b, the narrowings of parameters. Call this the delegation's **grant**.
Today the grant has the standing of a file:

- It lives in `delegations.json` in pledge's state directory, mode 0600,
  written atomically (`crates/p-ledge/src/delegations.rs`, `Delegations::save`). The
  directory is the person's, mode 0700
  ([`crates/p-ledge/doc/keys-on-a-mac.md`](../../crates/p-ledge/doc/keys-on-a-mac.md) section 2).
- `crates/p-ledge/SPEC.md` section 4 says so: "Like the ceilings, this is pledge's own
  store and check: no key enforces it". The same section says of
  `own-keys.json` and section 8 of `config.json` that the file is the
  person's and does not stand against a program that writes pledge's own
  state. The accepted ADR
  [`a-delegation-is-for-the-services-it-was-issued-with`](a-delegation-is-for-the-services-it-was-issued-with.md)
  states the same limit ("Whoever can use the person's automatic approval
  key without pledge ... is not held by it").
- pledge reads the file once, when it starts (`crates/p-ledge/src/shared.rs`, where it opens
  `delegations.json`), keeps it in memory, and writes the whole list back at
  every change. A file another program wrote counts from pledge's next
  start, and a program of the account can end pledge.

The key holder's allowlist
([`mac-holder-answers-only-an-allowed-caller`](../../crates/p-ledge/adr/mac-holder-answers-only-an-allowed-caller.md),
accepted 2026-12-03 as a check that answers only pledge, with no stored list) closes the path around pledge: only pledge has the keys that do
not ask sign. It does not close the path **through** pledge: a program that
writes `delegations.json` makes pledge itself sign more. The city mail draft
([`city-mail-as-a-procession-service`](city-mail-as-a-procession-service.md),
"What Q6 b rests on") rests the narrowing on the allowlist alone.

The operator's measure for the allowlist, 2026-12-03: "The list is guarded
like the keys: a change only through pledge with a presence check, never a
file another program of my account can write, or that program adds itself."
This draft applies that measure to the grant.

### What a program that writes the file gains today

Read from the code on `agent/main`, not run:

| Field | What a write does | What holds it today |
|---|---|---|
| `automatic` | raises the automatic ceiling | only the cap: an automatic ceiling above `internal`, `recoverable`, `brief` or above the ask ceiling is cut down (`crates/p-ledge/src/delegations.rs`, `Delegation::honoured`). So it can be raised **exactly to the city mail's send** (`recoverable`) |
| `ask` | raises the ask ceiling | nothing; what it gains is a dialog, not a signature |
| `services` | adds any host and service | the request must still be signed by a service key a known host certified (`crates/p-ledge/SPEC.md` section 4, step 2) |
| narrowings (to come, Q6 b) | removes or widens a narrowing | nothing |
| `withdrawn` | removes a withdrawal | pledge also asks its record of the broker's word (`crates/p-ledge/src/approvals.rs`, the check of `broker_state.is_withdrawn`); the broker refuses every request under a withdrawal it stored (`crates/p-age/src/register.rs`, module text) |
| `valid_until` | extends the end | the certificate's own validity, which OpenSSH checks when pledge verifies the call (`crates/p-act/src/sign.rs`, `verify_call_agent`; read, not run) |
| a whole new entry | a delegation for an agent key of its own | the certificate must verify under a delegation key that pledge made and the key holder lists (`crates/p-ledge/src/shared.rs`, `key_by_fingerprint`), and the broker checks it against the key in the site project. The delegation key asks at each signature (`crates/p-ledge/SPEC.md` section 2) |
| `other_service_refused` | suppresses the once-told warning | nothing |
| delete | ends delegations | nothing; it narrows |

So the fields that widen what pledge lets through, and that nothing outside
the file holds, are the **automatic ceiling, the services and the
narrowings**. They are fixed at issuing and never change afterwards; only
`withdrawn`, `last_asked` and `other_service_refused` change later.

### What is already signed at issuing

The agent's certificate is signed with the person's delegation key, which
asks for the person at each signature, enforced by the Secure Enclave on a
Mac (`crates/p-ledge/SPEC.md` section 2). The certificate is inside every call's
signature (`doc/approval-formats.md` section 3.1), so pledge
verifies it at every request (`crates/p-ledge/src/approvals.rs`, `verify_call_agent` with
the issuer key). The question at issuing already lists the groups, the
ceilings and the services (`crates/p-ledge/SPEC.md` section 4, "Issuing"), and the
city mail draft adds the narrowings to it.

### The options

#### Q1. What fixes a delegation's grant

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **Nothing more.** A row in the attack table says what a written file gains | nothing | nothing against a program of the account | the table above. An automatic `mail_send` rests on the agent's sandbox not writing pledge's directory, which was not looked at |
| b. **A digest of the grant in the agent's certificate.** At issuing pledge draws 32 random bytes (the salt), keeps them in the entry, and puts SHA-256 over a fixed word, the salt and the grant's canonical bytes into a new extension `grant@procession`. The certificate is signed by the delegation key as today. At every request pledge recomputes the digest from the stored entry and compares it with the extension of the certificate in the call's signature; a difference refuses the request `unavailable` and is told once | a format change: section 3.1 of `approval-formats.md` ("nothing else" admits one more extension), p-act's reader, the broker and every service by rebuilding, the canonical bytes written down; pledge writes and checks it; the issuing reader checks the extension is the digest of the grant the person chose. No new store, no key holder operation, no keychain item | a written grant is refused, not honoured: the grant changes only through a signature of a key that asks, enforced by the key hardware, and the broker checks that certificate against the key the site enrolled. It holds against a fault in how pledge writes the file too. The broker and the agent learn a digest, not the grant: the salt stays on the Mac | the fields outside the grant: a withdrawal removed before the broker stored it, the once-told warning, deletion. A program that reaches the asking key holder before the allowlist covers it can show a prompt of its own words for a certificate of its own grant (attack 2 of `keys-on-a-mac.md`): the person's attention, not pledge, stands then |
| c. **A tag by the key holder**: the store, or each entry, tagged with HMAC-SHA-256 under the key holder's own secret, as the holder tags its key items ([`mac-holder-tags-its-own-keys`](../../crates/p-ledge/adr/mac-holder-tags-its-own-keys.md)) | two operations in the holder protocol (tag, check), Swift in the holder, the fake, hand checks; nothing on Linux, where the holder is files | a written entry without a good tag is not used | rests on the allowlist (any caller of the holder can have a grant tagged) and on the holder's secret (attack 15: a secret planted before the first key tags anything). A tagged old file can be put back (rollback) |
| d. **The store as a keychain item** whose access list names the holder or pledge | as c, plus the store moves out of the state directory | reading by another program | the keychain lets another program delete and add an item without a prompt (`keys-on-a-mac.md` attack 15, seen 2026-12-01), so a planted item needs the tag of c anyway: d is c with more cost |
| e. **The broker keeps the grant**: pledge registers ceilings, services and narrowings with the delegation, and the broker refuses an automatic approval above the registered automatic ceiling, for a service not registered, or outside a narrowing | the register's format, the broker's check of an approval's mode, the pattern engine in the broker; it reverses the accepted ADR's "The broker and the services do not learn the binding" | a second party checks the grant, also against a fault in pledge | the broker learns what each delegation may do, narrowings included (recipients' names in a pattern). Without a broker (stage 1) nothing holds |

**On Linux** pledge has only the form with keys in files (`crates/p-ledge/SPEC.md`
section 8: "That form protects nothing and says so when it starts"): a
program that reads the automatic key file signs without pledge, so no option
here protects anything on Linux until a Linux form keeps keys in hardware,
which no page plans. b costs nothing extra there (the same code), c and d
have no holder to tag with.

**Recommendation: b.** It applies the operator's measure without a new
store: the grant changes only through a signature that the key hardware
asks the person for, the same one that issuing makes today. It does not rest
on the allowlist or on the key holder's secret, which c does, and it does
not tell the broker the grant, which e does. e can follow later as a second
check without undoing b.

#### Q2. Does the same measure apply to the other files of the state directory

`own-keys.json`, `programs.json`, `answers.jsonl`, `services.json`,
`config.json` and the record have the same standing today (`crates/p-ledge/SPEC.md`
sections 2, 8 and 11; `keys-on-a-mac.md` section 2). Which of them widens
what pledge lets through was not read for this draft; `config.json` is
already to be fixed in the build of the Mac package (the allowlist draft,
L8).

| Option | What it costs | What it leaves open |
|---|---|---|
| **a. This draft fixes the grant only**; a review of the other files is a further question to the mayor | nothing now | what the other files widen, unknown until read |
| b. One mechanism for the whole state directory (c of Q1, a tagged store) | c's cost, and a protocol for every file | as c of Q1 |

**Recommendation: a.**

## Decision

Decided by the operator on 2026-12-03: Q1 b, as a principle, and the same
principle for every state file of pledge (Q2). In their words:

> Q1: b, as a principle: what pledge lets through is covered by a signature
> with my key; a file alone widens nothing. That is how I always understood
> a delegation. Record the principle in the ADR, so that no later draft
> departs from it again; the digest in the certificate is its form for now.
> Part 7 of the city mail MVP can go on with this answer.
>
> Q2: the same principle for every state file of pledge (own-keys.json,
> programs.json, services.json, answers.jsonl, config.json, the record).
> The designer checks each against it next and brings what does not hold as
> a draft with questions.

### The principle

**What pledge lets through is covered by a signature with the person's key.
A file alone widens nothing.**

- It binds every later draft and every build of pledge. A design in which a
  file, an entry or a stored value that pledge reads makes pledge sign more,
  sign without asking where it would ask, or ask where it would refuse,
  departs from this decision: it needs a decision of the operator that
  supersedes this one, not a draft that leaves the principle out.
- What pledge lets through is everything that decides what it signs or puts
  to the person: for a delegation its ceilings, its services and its
  narrowings, and whatever later takes a part in that decision.
- What follows from the second sentence: the signature that covers a grant is
  one the person gave for that grant, by a key of theirs that asks for the
  person at that signature, over a question that shows what it grants. A
  signature pledge could make from the file without the person, with the key
  for automatic approvals or a key in a file, would let the file alone
  widen, so it covers nothing.
- A file may narrow: a withdrawal, a deleted entry, a warning kept. That is
  not widening, and the principle does not ask a signature for it.
- The principle holds for every state file of pledge, not only for
  `delegations.json` (Q2). Each file is checked against it next; what does
  not hold comes to the operator as a draft with questions. Until that check,
  what a file other than `delegations.json` lets a writer widen is not known.
- Where pledge has no key that asks, the form with keys in files on Linux
  (`crates/p-ledge/SPEC.md` section 8), the principle is not met, and pledge
  says so when it starts. This decision does not change that.
- The principle is what holds; a form is how. The digest below is its
  present form for a delegation's grant. A further form, such as the
  broker's check of Q1 e, may be added beside it; a form that replaces the
  digest must hold the principle as the digest does.

### Its present form: the digest of the grant in the certificate

```mermaid
sequenceDiagram
    participant P as person
    participant L as pledge
    participant H as asking key holder
    participant B as broker
    participant A as agent
    P->>L: agents start: groups, ceilings, services, narrowings
    L->>L: draw salt; digest = SHA-256(word, salt, grant)
    L->>H: sign the certificate with grant@procession = digest
    H->>P: presence check, the question lists the grant
    P-->>H: finger or password
    H-->>L: certificate
    L->>L: delegations.json: the entry, its salt
    L->>B: register the certificate
    L-->>A: key and certificate
    A->>B: a call, the certificate inside its signature
    B->>L: the request
    L->>L: digest of the stored entry == extension in the call's certificate?
    L-->>B: refuse unavailable if not; else rate as today
```

- **The grant** is the automatic ceiling, the ask ceiling, the services
  (host and name, sorted) and the narrowings (service, action, position
  name, the exact values or the pattern, sorted). Its canonical bytes are
  written into `approval-formats.md` with the extension: a fixed word that
  names the version, then each part length-prefixed, so that no two grants
  give the same bytes.
- **The extension** `grant@procession` holds the digest in lowercase hex. A
  certificate without it is not pledge's of this version: an entry without a
  salt is one issued before, and is treated as an entry without services is
  now (refused, the person told once to start the agent again). Delegations
  last at most a day, so none survives long.
- **The check** comes in step 1 of `crates/p-ledge/SPEC.md` section 4, once the call
  verifies under the delegation and before the service binding. A mismatch
  refuses the request with `unavailable` (pledge's own stored data is
  unusable), not with a new reason: the agent learns nothing of the grant.
  pledge tells the person once per delegation that its entry was changed
  outside pledge, and `pledge agents list` marks it.
- **The broker and the services** accept the extension and do not read it.
  "Nothing else" in section 3.1 becomes "nothing but `groups@procession`
  and `grant@procession`".
- **What stays the file's**: `withdrawn`, `last_asked`,
  `other_service_refused`. A withdrawal is held by the broker once it
  stored it; until then only by the file.

## Consequences

### For the city mail's automatic sends

An automatic `mail_send` under a raised ceiling then rests on three things:
the key holder's allowlist (nothing signs around pledge), this digest
(nothing widens pledge), and pledge's code. The city mail draft's
"What Q6 b rests on" names the allowlist alone; with this decision it names
both, and its table "What of the approval system comes first" gains the row
"the grant fixed in the certificate: yes, before any automatic send, not
built". Until both are built the operator does not raise the automatic
ceiling for the service, as that draft already says for the allowlist.

### For the order of the MVP's steps

- **Step 7** (p-act and the broker: the service entry's narrowable
  positions) landed without the certificate's change. That change is a piece
  of its own, before pledge's: the extension in section 3.1, the grant's
  canonical bytes, p-act's reader. The broker, every service and `pact` take
  it by rebuilding, before any pledge issues such a certificate: a pledge of
  this version breaks a broker, a service or a `pact` of the version before,
  whose reader refuses any extension but `groups@procession`
  (`crates/p-act/src/sign.rs`, the error "only `groups@procession` is
  allowed").
- **pledge's part** writes the salt and the extension at issuing, checks the
  digest at each request, tells the person once and marks the entry in
  `agents list`. It needs the format piece and does not need the key
  holder's allowlist. The narrowing is designed into the grant's bytes from
  the start, so step 8 (pledge: the narrowing) puts its narrowings into
  those bytes and needs no second format change.
- **Step 9** gains a hand step: with the raised ceiling, `mail_send` to the
  mayor passes; then the entry's automatic ceiling or narrowing is edited in
  `delegations.json` and pledge started again; the next send is refused
  `unavailable` and pledge says once that the entry was changed.
- Steps 1 to 6 do not change.

### What the pages say when it is built

- `crates/p-ledge/SPEC.md` section 4: "Like the ceilings, this is pledge's own store and
  check: no key enforces it" becomes: the grant is fixed by a digest in the
  certificate, which the delegation key signs at issuing; the file keeps the
  salt; a changed entry is refused.
- `approval-formats.md` section 3.1: the extension and the canonical bytes.
- `keys-on-a-mac.md` section 4: a row "another program writes pledge's
  `delegations.json`", against it the digest, left the withdrawal before the
  broker stored it and the once-told warning.
- The accepted ADR on services: a correction is not needed; its
  consequences already name a certificate extension as a later step. Its
  sentence "Nothing signed changes" stays true of that decision.

### Not verified

Nothing here was run, and no macOS step was taken:

- that OpenSSH's `ssh-keygen -s` with `-O extension:grant@procession=<hex>`
  makes a certificate that `-Y verify` accepts, as section 3.1 records for
  `groups@procession` with OpenSSH 10.2;
- that `ssh-keygen -Y verify` checks the certificate's validity at the
  moment of verifying, so that `valid_until` in the file cannot extend it.
  A test on `agent/main` says so: an expired delegation's certificate is
  refused (`crates/p-act/tests/ssh.rs`, "An expired delegation"); it was
  not run for this decision;
- whether the agent's sandbox on the Mac can write pledge's state directory
  or start the key holder (the city mail draft says the second was not
  looked at; neither was the first);
- what `own-keys.json`, `programs.json`, `answers.jsonl`, `services.json`,
  `config.json` and the record let a writer widen: the next check, by the
  operator's answer to Q2;
- whether a broker word kept in pledge's state (`broker_state`, read by the
  withdrawal check) can be written by another program; it was not read.

## Corrections

- 2026-12-03: under Context, the key holder's allowlist, "proposed", became
  "accepted 2026-12-03 as a check that answers only pledge, with no stored
  list". The operator decided that ADR the same day: the holder answers only
  pledge, for good, and no list is stored or grows. Wherever this ADR says
  "the allowlist", it means that check. The decision is unchanged.
- 2026-12-03: under Q1, option c, "and as the allowlist's stored item would
  be" was removed: there is no stored item. The decision is unchanged.
- 2026-12-03: under Consequences, "For the order of the MVP's steps", `pact`
  was added to what takes the format piece by rebuilding: it judges the
  certificate in its bundle with the same reader
  (`crates/p-act/src/pact/bundle.rs`). Run: a `pact` built from the commit
  before the format piece refused a bundle pledge issued with
  `grant@procession`; one built after it took the bundle. Where this ADR
  names the broker and the services as what must be rebuilt, `pact` belongs
  to them. The decision is unchanged.
