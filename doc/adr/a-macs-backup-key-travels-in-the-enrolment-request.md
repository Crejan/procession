---
id: a-macs-backup-key-travels-in-the-enrolment-request
title: pledge makes preserve's bound key at setup and sends its public half in the enrolment request, under the one-time code's tag, as it sends the four keys
date: 2026-12-07
status: accepted
---

# pledge makes preserve's bound key at setup and sends its public half in the enrolment request, under the one-time code's tag, as it sends the four keys

Accepted: decided by the mayor, 2026-12-07, option D.

Sources are `path:line` on procession `agent/main` at `7405246` and fundament
`agent/main` at `6ebf7194`; a path of fundament is named with its project
first. Nothing was built or run. Each point says whether it **works out** an
accepted record or a SPEC (with the place), or is **new**.

## Context

**The gap.** Setup step 4 of
[`a-mac-gets-its-backup-target-from-the-site-bundle`](a-mac-gets-its-backup-target-from-the-site-bundle.md)
has preserve's app show the bound key's public half as one `authorized_keys`
line, to be sent to an administrator by any channel (`:171-173`); an
administrator enters it in the site's model (`:174-175`). fundament holds it
as `mac_backup.key` (fundament `doc/model/people.md:556-560`), entered by hand
from what the person sent (fundament `doc/operate/add-person.md:174-175`), and
installs it by hand as the only line of the account's authorized keys
(`:189`). Nothing tells the administrator that the line is pledge's bound key
for preserve on that person's Mac: no tag, no signature, no comparison.

**What it protects, from whom, by which path.** The line opens the login to
the person's backup account at the provider: the repository's ciphertext,
deleting it down to the provider's snapshots
(`a-mac-gets-its-backup-target-from-the-site-bundle.md:301-306`), and the
account's quota. Two senders can put another key there:

1. Anyone who can write to the administrator as the person. Their own key
   gets the login; the person's backup never logs in.
2. A program in the person's session, or a false pledge or app, that shows
   the line of a key it holds itself with the words preserve's app uses. Its
   key is not in the Secure Enclave: it is usable from anywhere, after the
   Mac is cleaned and until offboarding. Everything
   [`preserves-bound-key-only-over-xpc`](preserves-bound-key-only-over-xpc.md)
   protects (the key is used only by the signed preserve) rests on the line
   being that key.

The trust boundary: from a channel nobody authenticates, and from any
program of the person's account, into the site's model, which the site
treats as its own statement. Installing a login key widens something, so it
needs a check of its own
(`doc/adr/mac-apps-from-atticus-behind-the-sockets.md:55-56`, requirement 8).

**What the administrator checks today for the other keys.** The four keys
travel in the enrolment request (`doc/approval-formats.md:653-710`,
`crates/p-ledge/SPEC.md:144-149`), and fundament takes them only after, in
order (fundament `doc/model/approvals.md:455-472`):

- the tag under the one-time code, which reaches the person by another
  channel than the bundle (`doc/approval-formats.md:545-546`; fundament
  `doc/operate/add-person.md:137`): the keys come from whoever holds bundle
  and code. "That the keys are this person's is said by the tag alone"
  (`doc/approval-formats.md:702-703`);
- the signature by the connection key named in the request: the sender holds
  it (`:702`);
- `site`, `person`, `invite`, `bundle` and `expires` against the invitation;
- with `--in-person`, the administrator compares the four fingerprints that
  `enrol` prints with those on the person's screen and records the date
  (fundament `doc/operate/add-person.md:139`, `doc/model/approvals.md:474-482`).

**What binds them to the Secure Enclave of that Mac: nothing the site can
check.** No attestation is read; the site trusts that the request came from
the real pledge, which makes keys only in the key hardware
(`crates/p-ledge/SPEC.md:141`) and names only keys it wrote down as its own
(`:154-167`). pledge alone signs in a namespace ending in `@procession`: the
agent socket refuses such a signature with any key (`:136-138`). The
enrolment's assurance is therefore: the request came from a pledge that held
the code, and, in person, the screen showed the same keys.

**Why the bound key does not travel that way today.** Point 2 of the backup
record decided "pledge makes no key for the backup at setup: the bound key is
made later, by the person, for the program"
(`a-mac-gets-its-backup-target-from-the-site-bundle.md:122-124`;
`crates/p-ledge/SPEC.md:1080-1082`). That point was the mayor's, working out
the SPEC, not the operator's (`:10-18`). The VPN key shows the other way is
already built: made at setup, its signing request carried in the enrolment
request exactly when the bundle has `vpn` (`doc/approval-formats.md:677`),
and made in a setup again where pledge holds none
(`crates/p-ledge/SPEC.md:1129-1131`).

A bound key is already made for a program's name, not for the peer that asks:
preserve's app asks `keys.create` for a key whose program is
`signed:<team>:de.c-it-work.procession.preserve`, and "a bound key is made
for a name that a signature gives and for no path"
(`crates/p-ledge/SPEC.md:928-935`). pledge's XPC service judges preserve by
that requirement on every message
(`preserves-bound-key-only-over-xpc.md:90-97`). So pledge can make that key
itself, at setup, for the same name.

## Decision

### The options

| Option | What it protects | What it costs | What it leaves open |
|---|---|---|---|
| A. As built: a line by any channel | nothing | nothing | both senders above; the bound key's protections rest on an unchecked line |
| B. The administrator compares the line's fingerprint with what the person's `pledge keys list` shows, in person or by phone | sender 1 | a comparison per Mac by the administrator; no record binds the line | sender 2 where the person reads a false display; a line nobody compares |
| C. A statement of the bound key signed by the enrolled connection key, in a namespace of its own, sent by any channel; fundament verifies it against the person's `approval_keys` | both senders, as far as the connection key is pledge's | a new document form, a pledge command that writes it, a fundament command that reads it, a second path into `mac_backup.key` | nothing beyond the enrolment's own limits; serves a bound key replaced without a new invitation |
| D. pledge makes the bound key at setup and names it in the enrolment request (`backup_key`), exactly when the bundle has `backup`; `fundament person enrol` writes `mac_backup.key` | both senders, exactly as for the four keys: tag, signature, `--in-person` | point 2 and setup steps 3 to 5 of the backup record change; a fifth key at setup; fundament reads one optional member | the enrolment's own limits (below); a bound key replaced alone takes an invitation and a setup again |

### The choice

Option D.

1. **The enrolment request gains `backup_key`.** New, for
   `doc/approval-formats.md` section 12, after `vpn_request`:

   | Member | Type | Meaning |
   |---|---|---|
   | `backup_key` | string, optional | the public half of the bound key pledge made at this setup for preserve's login to `backup.user` at the host key of the bundle's `backup.host_key`, one key line. There exactly when the bundle it answers has `backup` |

   It is no approval key: it stays out of `keys`, whose four purposes stay
   four. It is ECDSA P-256 (a Mac's holder makes no other,
   fundament `doc/operate/add-person.md:174`), and none of the four keys and
   not the key of `vpn_request` (compared as keys). An absent `backup_key` is
   left out, never `null`, as `vpn_request` is (`:688-689`). The tag and the
   signature cover it, since it lies in the document. A reader takes it only
   under the rules that take the four keys (`:702-708`). Works out
   `doc/approval-formats.md:677`, `:679-680`.

2. **pledge makes the bound key at setup.** Replaces point 2's last sentence
   of the backup record (`:122-124`) and `crates/p-ledge/SPEC.md:1080-1082`.
   For a bundle with `backup`, `pledge setup`:
   - names it in its one presence check beside the four purposes, as it
     names the VPN key (`crates/p-ledge/SPEC.md:1027-1036`): a key for
     preserve's backup to `backup.user` at `backup.host`. The holder's words
     stay the four purposes;
   - in point 6 makes it through the holder of its protection: purpose
     `bound`, program `signed:<pledge's own team>:de.c-it-work.procession.preserve`,
     user `backup.user`, the host key's fingerprint, written down as pledge's
     own (`:154-167`) with its event `key-created`;
   - in point 7 names it as `backup_key`.

   A pledge that cannot name preserve by its own team (no release's pledge,
   `crates/p-ledge/SPEC.md:937-939`) or that holds its keys in files refuses
   a bundle with `backup` before anything is asked (`unavailable`), as a
   holder refuses one with `vpn` (`doc/approval-formats.md:710-712`). A
   site's Mac runs a release's pledge (fundament `doc/operate/add-person.md:126-128`).
3. **Setting pledge up again.** Works out `crates/p-ledge/SPEC.md:1129-1131`.
   A setup again names the bound key pledge holds for that program, user and
   host key fingerprint; where it holds none (the site added the backup
   later, the provider's host key or the account changed, or the key ended),
   it makes one, as it makes a missing VPN key. A bound key for an earlier
   login stays and is offered for that login only; the person retires it.
4. **preserve's app makes no key.** Replaces setup steps 3 to 5 of the backup
   record (`:168-175`). The app asks `keys.list` and finds the bound key for
   preserve, `backup.user` and the host key's fingerprint. None: it says to
   set pledge up again from a new invitation and stops. It shows no line and
   asks the person to send nothing. Its rule on `control.sock` narrows to
   `status`, `keys.list` and `backup.target`; `keys.create` leaves it
   (`crates/p-ledge/SPEC.md:928-933`). New; narrows point 4 of the backup
   record.
5. **fundament takes it with the four keys.** Works out fundament
   `doc/model/approvals.md:455-472`. `fundament person enrol` takes
   `backup_key` exactly when the invitation's record says the bundle had
   `backup` (the record already holds it, fundament
   `python/cli/src/fundament_cli/person.py:192-194`), refuses it otherwise
   as it refuses a `vpn_request` that does not match (`:269-270`), writes it
   as `mac_backup.key` of the person's row, and prints its fingerprint with
   the four, so `--in-person` compares five. The hand entry of the line goes.

### Why

- It answers the question with the check the site already trusts for the
  person's keys: the administrator learns nothing new and enters nothing by
  hand.
- It narrows `control.sock`: preserve's app loses the one command it had that
  widens something.
- C protects as much but adds a second document form and a second way into
  the model, for a case (a bound key replaced without a new machine) that
  D serves with an invitation and a setup again, as the backup record already
  asks for a new target (`:290-291`).
- B rests on a display a program in the session can imitate; A leaves the
  login to whoever writes first.

### Whose decision

The mayor's. D works out requirement 8 of the apps record with the form the
site already uses for the person's keys, and it changes a point of an
accepted record that was the mayor's working out of the SPEC, not a decision
of the operator. Nothing in it sets what the product or a site should be.
Option A would be a risk only the operator can accept.

### Hand check

At the release candidate, in the hand script of preserve's first backup and
restore; no run is asked now.

- `mac_backup_key_is_the_enrolled_bound_key`: after `pledge setup` from a
  bundle with `backup` and `fundament person enrol --in-person`, the row's
  `mac_backup.key` has the fingerprint that `pledge keys list` on the Mac
  shows for the bound key of preserve, and preserve's first backup logs in
  with it.

### Pieces to build, in order

1. **The format**: `doc/approval-formats.md` section 12, `backup_key` and its
   rules; an example enrolment `noa-lab.enrolment` beside
   `crates/p-ledge/contrib/noa-lab.pledge`.
2. **fundament's reader**, before any release that sends `backup_key` is
   pinned: its reader refuses an unknown member (fundament
   `python/cli/src/fundament_cli/enrolment.py:201-202`, `_read` at `:266`),
   so a request with `backup_key` would be refused whole. The places:
   - fundament `python/cli/src/fundament_cli/enrolment.py:201-202` (the
     request's members: `backup_key` beside `vpn_request`, with `required=False`),
     `:296-302` (`read_document`), and a check that it is none of the four
     keys and not the key of `vpn_request` (`:154-158`, `:324-325`);
   - fundament `python/cli/src/fundament_cli/person.py:259-270` (`_accept`:
     there exactly when the record's `backup` is `yes`), `:352`, `:381`
     (writing `mac_backup.key` with the four rows), `:427-430` (the fifth
     fingerprint);
   - fundament `doc/model/approvals.md:455-482`, `doc/operate/add-person.md:139`,
     `:171-176` (the person's line and the operator's hand entry go; `enrol`
     writes the key), `doc/model/people.md:556-560`, and the release floor
     the finding names (fundament
     `python/model/src/fundament_model/approvals.py:315-331`).
3. **pledge**: setup and setup again of points 2 and 3, the enrolment
   request's member, the refusal for a pledge that cannot name preserve,
   the rule per command and peer without `keys.create` for preserve's app
   (`src/control_rules.rs`), and `crates/p-ledge/SPEC.md` sections 2 and 7.
4. **preserve's app**: setup steps of point 4 (the cut's piece 22).

## Consequences

- A Mac's backup key reaches the site only in an enrolment request, with the
  same tag, signature and comparison as the four keys.
- On acceptance, the backup record names this record at its head as the
  replacement of point 2's last sentence, point 4's `keys.create` for
  preserve's app and setup steps 3 to 5, as it names
  [`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md)
  for step 7.
- A site that adds a person's backup after their setup sends a new
  invitation; the setup again makes the key.

### What is left open

- **The enrolment's own limits.** Whoever holds bundle and code enrols keys
  of their own as the person (fundament `doc/model/approvals.md:447-448`);
  the code's other channel and `--in-person` are what stand against it, for
  the backup key as for the four.
- **No attestation.** Nothing the site can check proves a key is in the
  Secure Enclave; the site trusts the pledge that held the code. A program
  that writes pledge's own state is not stood against
  (`crates/p-ledge/SPEC.md:166-167`).
- **A bound key replaced alone** takes an invitation and a setup again. If
  that proves too heavy, option C can be added later without changing D.

## Corrections

- 2026-12-07: point 2 says pledge refuses such a bundle "as a holder refuses
  one with `vpn` (`doc/approval-formats.md:710-712`)". No key holder refuses a
  bundle with `vpn`: pledge keeps the VPN key in a file under every form of
  keys (`crates/p-ledge/SPEC.md`, section 7). The sentence of section 12 the
  record cites was out of date and is corrected there. The refusal of a bundle
  with `backup` stands as decided.
