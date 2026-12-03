---
id: pledge-state-files-against-a-file-alone-widens-nothing
title: pledge's state files against the principle that a file alone widens nothing; a program's admission, a lost narrowing and the site's anchors
date: 2026-12-03
status: proposed
---

# pledge's state files against the principle that a file alone widens nothing; a program's admission, a lost narrowing and the site's anchors

## Context

The operator decided on 2026-12-03 that what pledge lets through is covered
by a signature with the person's key, and that a file alone widens nothing
([`a-delegations-grant-is-fixed-in-its-certificate`](../../../doc/adr/a-delegations-grant-is-fixed-in-its-certificate.md),
section "The principle"). That decision covers `delegations.json` by the
grant's digest. For the other state files the operator asked for a check of
each, and for a draft with questions where one does not hold. This is that
check.

The measure is the bead's: what somebody who can write the file, and nothing
else, can make pledge sign, sign without asking, or put to the person, that
no signature with the person's key covers. Where a gain needs a further
means (a service or broker of the writer's own, a key planted in the key
holder's place), the table says so. A program of the person's account can
write the state directory (mode 0700, the person's own:
[`keys-on-a-mac.md`](../doc/keys-on-a-mac.md) section 2) and can end pledge,
so a file it writes counts from pledge's next start.

### The files

Read from the code on `agent/main` at `b78b4ac`, not run; the rows for
`own-keys.json` and the record again at `d644f27`, which landed the refusal
to rebuild a deleted `own-keys.json`.

| File | What it holds | Who writes it | What a writer alone gains | Holds |
|---|---|---|---|---|
| `own-keys.json` | the public half, purpose and protection of each key pledge made (`SPEC.md` section 2, "Which keys are pledge's") | pledge, when a key is made or retired (`src/own_keys.rs`, `add`, `remove`) | nothing. A key counts as pledge's only if the file **and** the key holder's own description agree on purpose and protection (`src/own_keys.rs`, `has`); the purpose comes from the holder's description, which the holder tags on a Mac (`keys-on-a-mac.md` attack 15). A written entry for a key the holder does not list, or with another purpose, makes no key usable; a deleted entry makes a key `not-own`. With a further means, a secret of the writer's own planted where the holder keeps its secret (`keys-on-a-mac.md` attack 15, "What is left"), the holder lists a key the writer made, and a written entry for it makes it pledge's: offered, used, and named to the site in a later enrolment request (`SPEC.md` section 2). The file stands against what lies in the holder's place, not against a program that writes pledge's state (`src/own_keys.rs`, module text) | **yes** against a writer alone; with a planted secret, no: attack 15's gap, below |
| `programs.json` | for each program, `admitted` or `blocked` (`src/shared.rs`, `load_programs`) | pledge: a block at once; admitting generally and lifting a block only after a presence check (`src/control.rs`, `program_decision`) | an `admitted` line for any program it names, also one that "admit generally" would never be offered for ([`admit-generally-only-identified-code`](admit-generally-only-identified-code.md)): that program skips the dialog about an unknown program, and its signing requests go straight to the presence check. Loading checks only the name's form and the word (`src/shared.rs`, `load_programs`). A shared key still never signs without the person: each signature has its own presence check (`src/policy.rs`, module text) | **no**: Q1 |
| `answers.jsonl` | `used` (a call's identifier with its request's hash) and `answer` (pledge's answer for a request's hash, until the deadline) (`src/answers.rs`, module text) | pledge, appended; compacted when it opens | nothing that reaches a service. A written `approved` answer is returned as it is (`src/approvals.rs`, `answer_from_stored`), but a service takes an approval only if it verifies over the service's own request (`crates/p-act/src/sign.rs`, `verify_approval`; `crates/p-act/src/service/core.rs`, where it calls it), so only a signature the person's key made for exactly that request is any use. A written `declined` or `refused` narrows. A deleted `used` line lets a second request under one call be rated; the service's own store refuses a used identifier before it submits (`crates/p-act/src/service/core.rs`, `call-used`), and the second request is still inside the grant the certificate covers | **yes**, but for the lost `used` line: Q2 |
| `config.json` | the person, the site, the broker's address and anchors (`tls_root`, `site_ca`, `ssh_ca`), `hosts` with their keys, `services` with URLs, `key_holder`, `dialog`, limits (`src/config.rs`) | the setup, from a bundle checked by the administrator's code and one presence check (`SPEC.md` section 7, points 1 to 3) | without `key_holder` and `dialog` pledge starts with keys in files, has none of the holder's keys and says so (`SPEC.md` section 8): that narrows; it cannot name a program of its own (same section). With a host's key, a CA or a broker of its own **and** a service or broker of its own, the writer has pledge take that service for the real host: its requests are put to the person in the real host's name, and those under a delegation's automatic ceiling are signed (`src/approvals.rs`, step 2, the host key). Each such approval is over the writer's own request bytes, and no real service takes it (above). A broker of its own cannot pass on pledge's sign-in, which is bound to the TLS connection (`src/broker_link.rs`, the exported 32 bytes) | **yes** against a writer alone; with a service of its own: Q3 |
| `services.json` | the service entries pledge verified against `broker.ssh_ca`, as verified values, not the entry's bytes (`SPEC.md` section 4, "The services pledge knows") | pledge, after verifying an entry | as `config.json`: which key is a service's key (`src/approvals.rs`, step 2). "A restart does not verify it again: whoever can write it can write `config.json`" (`SPEC.md` section 4, "The store"). Where the file and `config.json` name different keys the request is refused (`HostKey::Differs`). **Besides, the narrowable places** (read at `a163e76`): which parameter a narrowed name is. A written place moves a narrowing to another parameter of the real service's own request, asked or automatic (below, "The narrowable places in `services.json`") | as `config.json`: Q3. The places: **no** against a writer alone; follows from the principle, no question (below) |
| the record (`record.jsonl`) | what pledge did, as a hash chain (ADR [`record-is-a-chain-of-raw-lines`](record-is-a-chain-of-raw-lines.md)) | pledge, appended | pledge reads it at start for two things: requests it was holding when it went down, which it only records as `lost` (`src/shared.rs`, `settle_lost`), and, **only when `own-keys.json` is missing and no entry's `started` carries `own_keys_file`**, which keys the holder lists that pledge made (`src/own_keys.rs`, `from_record`; `SPEC.md` section 2, "A file that is gone is not made again"). Deleting `own-keys.json`, also with `key-created` lines added, now makes no key pledge's. A writer who rewrites the record, drops the member and chains it anew still has the file rebuilt from its `key-created` lines: the chain has no key (`SPEC.md` section 6). On a Mac that takes a key the holder lists, so it needs the same planted secret as writing `own-keys.json` itself | **yes** against a writer alone; with a planted secret, no: the same gap as `own-keys.json`, by a second way, below |

Beside the six, `broker-state.json` (named under "Not verified" in the
principle's ADR): it keeps restrictions, which only narrow; certificates,
verified again when loaded; and the person's groups, shown and never trusted
(`src/broker_state.rs`, module text). It **holds**; a deleted restriction is
a lost narrowing (Q2), and the broker, which holds it too, still refuses.

On Linux pledge keeps its keys in files; a writer of the state directory
reads them and signs without pledge. The principle is not met there and
pledge says so when it starts (`SPEC.md` section 8). Nothing below changes
that.

### Where the key holder's allowlist meets this

The operator answered the allowlist's questions on 2026-12-03 (the
connecting process by its audit token; only pledge, for good, no stored
list), recorded in
[`mac-holder-answers-only-an-allowed-caller`](mac-holder-answers-only-an-allowed-caller.md)
by its own work, not here. It closes the path **around** pledge: nothing but
pledge has a key signed or a presence check asked. This check is the path
**through** pledge, a file pledge reads. The two meet at two points:

- With the allowlist, a program of the account can no longer show a
  presence prompt of its own words (attack 2 of `keys-on-a-mac.md`). What is
  left of that is Q3's case: pledge itself showing a request of the writer's
  own service in a real host's name.
- `key_holder` and `dialog` in `config.json` are fixed in the Mac package's
  build (the allowlist's draft, section "Where it enters the Mac package
  for persons (L8)"). That is the part of `config.json` that would otherwise
  widen, and it is already decided in that draft's direction.

### The narrowable places in `services.json`

Read on `agent/main` at `a163e76`, which built the narrowing of a
delegation's parameters; not run. The grant's canonical bytes hold for each
narrowing the service, the action, the position's name, the form and the
value, but no place (`src/grant.rs`, `canonical`). At each request pledge
turns the name into a place in the call's parameters by the entry it holds
(`src/approvals.rs`, `outside_the_narrowing`; `src/known_services.rs`,
`narrowable`), and that entry's places are those `services.json` holds,
not verified again at a restart (`SPEC.md` section 4, "The store"). A
carried entry that is not later than the one held is dropped unverified
(`src/known_services.rs`, `receive`), so a place written with the entry's
`at` kept stays after the next sign-in too.

A writer of `services.json` alone swaps `"to":0` and `"subject":1` of the
mail's `mail send`. A delegation narrowed to `mail_send.to=gastown.mayor`
then holds the subject, and any recipient passes, asked or automatic. The
request is the real service's own, signed by its real key, so the real
service takes the approval. Q3 a rests on what a real service takes; that
ground does not hold here, so the places are not part of Q3. They are a
departure from the principle as decided (every state file, Q2 of the
principle's ADR), and the form follows from it without a question:

- **The place need not be under the person's signature.** What a position's
  name means is the service's statement of its own parameters, and the
  service signs it: `narrowable` is a member of the entry's document, signed
  by the key the host's certificate certifies, the key that signs the
  service's requests too (`doc/approval-formats.md` section 13, point 2 and
  the paragraph after point 4). The person's key covers the name they
  narrowed, by the digest; the service's key covers where the name is. A
  place in the digest would add nothing the principle asks (at issuing it
  would still come from the service's statement) and would stop a delegation
  from following a release that keeps a name and moves its position, which
  the check does on purpose. What the principle forbids is that the place
  comes from a file alone.
- **The form: a name is placed only by an entry pledge verified since it
  started.** Places read from `services.json` are held as not verified in
  this run and are not used. A carried entry with the same `at` as an entry
  whose places are not verified in this run is verified and taken; the
  dropping of an entry that is not later stays for every other case. The
  broker sends every entry at every sign-in, and pledge judges a request only
  after the entries that came before it on the connection
  (`doc/approval-connections.md` section 5, "carried"). Until the entry has
  come, a request under a narrowing of that service is `unavailable`, not
  stored, as with no good entry today, and `agents start` offers no
  narrowing for it (`narrowing-not-offered`).
- **What it costs**: one verification of each entry with `narrowable` per
  start of pledge (not measured; such entries are few). No change to
  `services.json`'s form, to a wire format or to the digest.
- **What it leaves open**: a broker that withholds the current entry leaves
  narrowed calls of that service `unavailable`, which narrows. An older
  genuine entry put back into the file is not used; once the broker carries
  a later one, the later one is taken as today.

Until this is built, the operator raises no automatic ceiling for a
delegation with a narrowing.

### The options

#### Q1. What covers a program's general admission

Admitting a program generally and lifting its block are acts that end in no
signature; the accepted
[`presence-for-acts-without-a-signature`](presence-for-acts-without-a-signature.md)
has the key holder ask for the person's presence for them, states that
pledge's code, not a key, enforces it, and decides "No fifth key". The file
keeps the result with no check of its own.

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **As now**, with the exception written into the principle: an admission decides only whether the person is asked about the program first; every signature with a shared key still has its own presence check by the key hardware | nothing | nothing new | a written line admits any program, also one the dialog would offer only "once" |
| b. **The admission signed**: pledge has the delegation key (it asks at each signature) sign the program's identity and the word under a namespace of its own when the person admits or lifts a block; pledge verifies each line when it loads and treats a line without a good signature as unknown | a signature format and its check, the holder's sign for a non-certificate message (not verified that the holder signs one), every present admission asked again once | a written admission is unknown; no fifth key | an admission the person once signed and later forgot can be put back (an old line with its signature); only a counter outside the account would stop that |
| c. **An admission lasts until pledge exits**: `programs.json` keeps blocks only | the person admits each program again after each start of pledge (on a Mac, at each login), the SPEC's "from now on" becomes "until pledge exits" | nothing in a file admits; no format, no signature | nothing for admissions. A deleted block is Q2 |

**Recommendation: c.** It meets the principle by holding nothing in a file
that widens, at the price of one question per program per start, and needs
no new signature or format. The presence check at each signature stays as it
is. Take b if remembering an admission across starts is worth its format and
its rollback gap.

#### Q2. Is a lost narrowing a departure from the principle

The principle's ADR says a file "may narrow" and that a design in which a
file makes pledge "ask where it would refuse" departs. A writer can always
delete a line or the whole directory: a block in `programs.json`, a `used`
line in `answers.jsonl`, a restriction in `broker-state.json`, a withdrawal
before the broker stored it. No form pledge has holds a narrowing against
that, and the person is then asked again, or a request inside the grant is
rated again.

| Option | What it costs | What it leaves open |
|---|---|---|
| a. **No**: the principle is about what a file **adds**. A lost narrowing puts the decision back to the person or to the grant the certificate covers; nothing is signed that the person's key does not cover. The sentence "or ask where it would refuse" is read as a file that adds a standing, not one that loses one | nothing; one sentence in the principle's ADR under `## Corrections` | a blocked program is asked about again; one call can be rated twice where a service's own store failed; a withdrawal is held only by the broker once stored, as the principle's ADR already says |
| b. **Yes**: every narrowing kept so that its loss is seen | a counter or a seal outside the account; on a Mac the keychain does not give one (attack 15: items are deleted without a prompt) | not buildable with what pledge has; stays open |

**Recommendation: a.** b cannot be built with what pledge has, and a keeps
the principle where it bites: nothing a file adds widens.

#### Q3. What covers the site's anchors in `config.json` and `services.json`

The anchors (`broker.ssh_ca`, `broker.site_ca`, `broker.tls_root`, the
broker's address, `hosts`, and the verified entries) are the site's, entered
at setup under the administrator's code and one presence check, not under a
signature with the person's key. A writer gains from them only with a
service or broker of its own (table above).

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **As now**, with what "lets through" means written into the principle: what a real service takes. An approval over bytes a service of the writer's own made lets nothing through, since no real service verifies it | nothing; one paragraph in the principle's ADR | nothing new | a writer with a service of its own has pledge show its requests in a real host's name and sign those under an automatic ceiling; the person's attention, not pledge, stands against the shown ones; what they get signed is of no use to a real service |
| b. **A seal at setup**: the setup's presence check becomes a signature with the delegation key over the anchors; pledge checks it at each start and does not start on a mismatch; `services.json` keeps the entries' bytes and verifies them again at each start under the sealed `ssh_ca` | a seal file and its format, the setup's order (the key must exist before it signs), `services.json`'s form, a verify at every start, hand checks of a setup on a Mac | a written anchor stops pledge; no request in a real host's name from another service | an older setup's anchors of the same site with their seal can be put back (rollback) |

**Recommendation: a.** The gain needs a second means and buys nothing a real
service takes, and the sign-in to the broker is bound to the TLS connection.
b closes the dialog in a real host's name at the cost of a new format in the
setup, which the operator can take later without undoing a.

## Decision

To be decided by the operator: Q1, Q2, Q3 and Q4. Recommended: Q1 c, Q2 a,
Q3 a, Q4 b.

## Consequences

### What the pages say when it is decided

- With Q1 c: `SPEC.md` section 3, the table of answers: "admit generally"
  lasts until pledge exits; `programs.json` keeps blocks only. The
  `presence-for-acts-without-a-signature` ADR stays true: admitting is still
  an act without a signature, it is no longer kept.
- With Q4 b: `SPEC.md` section 2 loses "A state from before `own-keys.json`"
  and the limits of "A file that is gone is not made again"; a missing file
  is always handled as that point says now.
- With Q2 a and Q3 a: the principle's ADR gains, under `## Corrections`,
  that a lost narrowing is not a departure and that "lets through" is
  measured at a real service.
- Whatever is decided, the narrowable places: `SPEC.md` section 4, "The
  store" and "Narrowings", say that a name is placed only by an entry
  verified since pledge started, when that is built.
- `keys-on-a-mac.md` section 4: a row for `programs.json` (by Q1); attack
  15's "What is left" names the record beside `own-keys.json` until Q4 b
  removes it.

### Attack 15's gap: `own-keys.json` and the record

`own-keys.json` is what stands against a key planted with a secret of the
writer's own (`keys-on-a-mac.md` attack 15). An earlier text of this draft
said that pledge refusing to rebuild a deleted file from the record closes
the gap and needs no question. That was too strong. The refusal is built
(`d644f27`; `SPEC.md` section 2, "A file that is gone is not made again") and
narrows it; it does not close it.

**Measured by the principle.** A writer of one file alone gains nothing: a
deleted `own-keys.json` is no longer rebuilt, also with lines added to the
record, and a written entry or record line names no key the holder lists
unless a secret of the writer's own is planted. With that further means,
neither holds:

- the writer writes an entry for its key into `own-keys.json`, the file is
  read as it stands;
- or it deletes the file and rewrites the record without the member
  `own_keys_file`, chained anew, and pledge rebuilds the file from its
  `key-created` lines.

Both are the same capability: any program of the account writes both files
(mode 0700, the person's own). The record is a second way to the gap, not a
gap of its own, and the refusal shuts only the way that needs no write. The
refusal also shows nothing where the file was deleted before the first
`started` with the member, or once every such entry is trimmed (a `pledge
serve` that ran for over a year).

**What the gap reaches.** A key the writer made, and so knows, counted as
pledge's. Whatever pledge signs with it the writer could sign itself, and a
real service takes it only once an administrator has entered it, and a host
only once the person puts its public part where they log in. What it
adds is that a later enrolment request takes its keys from `own-keys.json`
(`SPEC.md` section 2), so the site is asked to enter the writer's key in the
person's name. Planting the secret first ends every key the holder had
(attack 15, "What is left"), except on a Mac where the holder has made no key
yet.

**What would close it.** Nothing in the state directory: whatever pledge
writes there, such a writer writes too. Dropping the one-time rebuild
removes the record's way and its two limits, and leaves the file's. Closing
the file's way needs an anchor the account cannot write; the one pledge
has is the site, which certifies the person's keys.

#### Q4. What stands against a planted key, by `own-keys.json` and the record

| Option | What it costs | What it protects | What it leaves open |
|---|---|---|---|
| a. **As built**: keep the one-time rebuild with the refusal; `keys-on-a-mac.md` attack 15 names the record beside `own-keys.json` under "What is left" | nothing | a deleted file, also with lines added to the record | a writer of the state directory with a planted secret, by the file or by a rewritten record; the record shows nothing before the first `started` with the member, or after a year of `pledge serve` |
| b. **Drop the one-time rebuild**: a missing `own-keys.json` is never made from the record; a start without it is handled as the refusal is now | a state from before `own-keys.json` takes no key: the person retires the keys as `not-own`, makes new ones, and an administrator enters them and blocks the old. Such a state is one of the builds tagged `release-2026-12-01` and `mac-unsigned-release-2026-12-01` (`6e29efc`, which has no `own-keys.json`), or older. The record is then read at start for lost requests only, and `from_record` and the member go | the record's way to the gap and both limits of the refusal | the file's way: a writer of the state directory with a planted secret writes the entry itself |
| c. **The site as the anchor**, beside b: a later enrolment request names for each purpose only the key the site has already entered for it, by the site's certificate pledge keeps; a different key goes only through a new setup, which the administrator handles as new keys | a check of the request against the certificates when pledge answers a later bundle, and a new rule in `SPEC.md` section 7; not verified that pledge holds a certificate for every purpose (below) | the site is never asked to enter the writer's key in a later request | the key is still pledge's on the Mac and offered there, which gives the writer nothing it lacks; a first setup on a Mac where the secret was planted before the holder's first key |

**Recommendation: b**, provided no person keeps a state from one of those
builds that should keep its keys; the operator knows where they were
installed. It takes the record out of the question of which keys are
pledge's, so attack 15's remainder is one file, as `SPEC.md` section 2
already says of it, and drops a path that exists for a state only test
installations had. Take c as well if a key named in a later enrolment
request should be bound to the site's own record; it is larger work and can
follow b without undoing it.

**The builder's choice** with the refusal, that pledge starts with no key
counted as its own rather than not starting, stands. It widens nothing: no
key is offered, used or named to a site. Not starting would take away
`pledge keys retire` and `pledge keys create`, which the remedy needs, and
the person is told at each start until a key is made. With b the same
choice holds for every missing file.

### What the principle's ADR already says that this does not change

The grant is covered by the digest; `withdrawn`, `last_asked` and
`other_service_refused` stay the file's. The ceilings, which
`presence-for-acts-without-a-signature` names as kept in pledge and not in
the certificate, are in the certificate's digest once that is built; that
ADR's context is corrected when it is built, not before.

### Not verified

Nothing was run; no macOS step was taken.

- The swap of narrowable places in `services.json`: read in code at
  `a163e76`, not run. That the broker's list at a sign-in reaches pledge
  before any request on that connection: read in
  `doc/approval-connections.md`, not in the broker's code.
- That the holder can sign a message that is no certificate with the
  delegation key (Q1 b, Q3 b): not read.
- That `programs.json` on a Mac holds code signing identities, not paths:
  the tests use paths (`src/control.rs`, the test of decisions about
  programs); the Mac's form was not read.
- That a service's approval check covers every byte of the request pledge
  rated, so that an approval over a writer's request is no use to a real
  service: read in `verify_approval`, not run.
- Whether the agent's sandbox on the Mac can write pledge's state directory:
  not looked at, as in the principle's ADR.
- How often pledge starts on a Mac (Q1 c's cost): not measured.
- Who still has a state from before `own-keys.json` (Q4): that the tags
  `release-2026-12-01` and `mac-unsigned-release-2026-12-01` name `6e29efc`,
  which has no `src/own_keys.rs`, was read in the guest's repository; where
  those builds were installed was not looked at.
- That a site's administrator, entering keys from a later enrolment request,
  sees a key that differs from the one entered for that purpose (Q4, what
  the gap reaches): not read.
- That pledge holds a certificate of the site for every purpose of its four
  keys (Q4 c): `broker-state.json` keeps certificates of the approval keys
  (`src/broker_state.rs`, module text); the other purposes not read.
- The refusal's message where pledge does not run from a terminal, and
  macOS: not run, as the builder of `d644f27` reports.
