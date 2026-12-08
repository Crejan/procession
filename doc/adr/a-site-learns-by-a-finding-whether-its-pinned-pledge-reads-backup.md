---
id: a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup
title: A site learns by a finding, not by a statement of the release, whether its pinned pledge reads the bundle's backup member
date: 2026-12-08
status: accepted
---

# A site learns by a finding, not by a statement of the release, whether its pinned pledge reads the bundle's backup member

Accepted on 2026-12-08, option B, decided by the mayor on the designer's
recommendation; works out the record
[`a-mac-gets-its-backup-target-from-the-site-bundle`](a-mac-gets-its-backup-target-from-the-site-bundle.md).

Sources are `path:line` on procession `agent/main` at `94e1262` and fundament
`agent/main` at `e681b6e9`; a path of fundament is named with its project
first. Nothing was built or run for this record.

## Context

[`a-mac-gets-its-backup-target-from-the-site-bundle`](a-mac-gets-its-backup-target-from-the-site-bundle.md),
accepted 2026-12-07, says that the site project writes `backup` only where the
release it pins reads it (`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:111-114`,
and the same in `doc/approval-formats.md:526-528`), and that fundament's query
for the object refuses where the pinned release does not read `backup`
(`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:244-246`,
"What the site delivers" 4).

fundament cannot do that. Its pin is a tag, a digest and a url (fundament
`python/model/src/fundament_model/approvals.py:303-310`); the bundle carries
`release.tag` and `release.sha256` (`doc/approval-formats.md:478-479`). A
release names its tag and its commit (`pledge --version`,
`crates/p-ledge/SPEC.md:1469-1471`) and no list of the members it reads. Built
instead in fundament:

- a check finding, one line while a person's row has `mac_backup`, naming the
  pinned tag and how an administrator tells from the release's commit whether
  it reads `backup` and sends `backup_key`; the administrator acknowledges it
  with the commit, or pins another release (fundament
  `doc/model/findings.md:409-430`, fundament
  `python/model/src/fundament_model/approvals.py:313-327`);
- `fundament person enrol` refuses a request without `backup_key` where the
  bundle it answers had `backup`, and the four keys with it (fundament
  `python/cli/src/fundament_cli/person.py:302`).

Where a site writes `backup` for a pledge that does not read it, that pledge
refuses the whole bundle at setup and names the member, as it does every
unknown member: the reader of `release-2026-12-01` knows `vpn` and then ends
with `finish` (`crates/p-ledge/src/site_bundle.rs:115-116` at that tag; today
`:119-120`), which refuses the first member left
(`crates/p-act/src/object.rs:183-188`, `crates/p-act/src/error.rs:25`). A pledge
that reads it but sends no `backup_key` is refused at enrolment (above). Each
way fails closed: no key of the request is certified or written. The first
keeps nothing on the Mac. In the second, pledge has already kept the bundle's
target at its setup (`keep_backup` in `crates/p-ledge/src/setup.rs` at
`3b2686c`), and the request's refusal does not take it back.

The commits: `3b2686c` makes pledge read `backup`, `352ee84` makes it send
`backup_key`. Both are ancestors of `94e1262`; no tag of the repository
contains either (the one release so far, `release-2026-12-01`, predates them).

### What is protected

Nothing of security turns on this choice. The bundle is authenticated by its
tag (`doc/approval-formats.md:461-463`) and the enrolment request by the code
(`doc/approval-formats.md:543-546`); a mismatched release cannot widen either.
What is at stake is the person's time: a setup that fails, then a new pin, an
install and an invite again.

## Decision

Option B. The options:

**A. A release states the members it reads.** pledge's package carries a list
of the site bundle's members its reader accepts (for example a line in
`BUILD-INFO`, `ci/package/README.md:243-244`), and fundament reads it before
it writes `backup`.

- Signed with what: only the pinned `release.sha256` can vouch for it, so the
  list must lie inside the package whose digest the site pinned. A list beside
  the release (its page, a separate file) is vouched for by nothing fundament
  checks; the Mac's Developer ID is not checked by fundament on Linux.
- Costs: fundament fetches and unpacks the pinned package at check or invite
  (today it holds the url and never reads the package for this); a new format
  to keep stable in pledge and in fundament; a list in pledge that must follow
  its reader (generated from it, or a test that they agree); and a release
  candidate that carries it, so the first candidate waits on a build piece.
- Protects: the refusal moves from the person's setup to the administrator's
  invite. No property of security is added.

**B. The record is amended to the finding.** "What the site delivers" 4 and
point 1's "Older readers" read: the site project names the pinned release in
a finding while a person has `mac_backup`, and an administrator answers it
from the release's commit; `person enrol` refuses a request without
`backup_key` where the bundle had `backup`. This is what fundament built.

- Costs: one administrator step per pin while anyone has `mac_backup` (a
  `git merge-base`, then an acknowledgement); if it is ignored, a setup fails
  closed and the person is invited again.
- Protects: the same as A in security; every wrong combination is refused,
  at setup or at enrolment.

### Recommendation

B. A buys an earlier refusal for a new format, a download in fundament and a
build piece in the release path, while B is built and fails closed in every
case. The finding's step is needed once per pin, and pins are rare. Should a
second optional member come into the bundle, the question can be asked again;
then a statement inside the package (A) costs one format for every member to
come.

The first release candidate does not wait on this: under either option it is
the first release that reads `backup` and sends `backup_key`, and B needs
nothing of it. Its release notes say so: a site pins this release or a later
one before it invites a person with `mac_backup`; an older pledge refuses such
a bundle at setup.

## Consequences

Under B, on acceptance:

- `a-mac-gets-its-backup-target-from-the-site-bundle` gains under
  `## Corrections` that point 1's "Older readers" and "What the site
  delivers" 4 read as in option B, naming this record.
- `doc/approval-formats.md:527-528` says the same: the site project names its
  pinned release in a finding where it writes `backup`.
- Nothing changes in pledge or its package.
