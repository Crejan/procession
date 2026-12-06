---
id: mac-key-handles-and-the-identity-on-the-same-mac
title: On a Mac, key handles live in the keychain, readable only by pledge signed with the owner's developer identity, which for now lies on the owner's own Mac; the asking keys use user presence
date: 2026-11-30
status: superseded
superseded-by: mac-holder-binds-each-request-to-pledge
supersedes: mac-key-handles-in-the-keychain
---

# On a Mac, key handles live in the keychain, readable only by pledge signed with the owner's developer identity, which for now lies on the owner's own Mac; the asking keys use user presence

## Context

The Secure Enclave makes P-256 keys and keeps none: it returns a handle (the
private key wrapped for this Mac's enclave), and whoever presents the handle to
the enclave gets a signature under the rule the key was made with. The owner's
hand checks of 2026-11-18 and 2026-11-20 showed what that means for a handle in
a file: another program of the same person, with another ad-hoc signature,
loaded a copied handle of a key without a presence check and signed at once,
with no prompt (checks 3a, 3c); with a key that asks, it raised the Touch ID
prompt under its own name and with its own words, and signed after the touch
(3b); a copy still signed after the original file was deleted (14). The first
answer (2026-11-18: handles in files for stage 2, said plainly) left the keys
that do not ask protected by file modes alone. On the asking keys, the first
answer was Touch ID only for confirmed approvals and delegations; with it, a
Mac with its lid closed and an ordinary keyboard could approve nothing.

[mac-key-handles-in-the-keychain](mac-key-handles-in-the-keychain.md) decided
this, and its consequence said that the developer identity is kept where
releases are built, not on the person's Mac. Releases are built on GitHub's
hosted runner, unsigned, and signed by hand on the owner's Mac, which is also a
person's Mac: the owner runs pledge there. On 2026-11-30 the owner was asked
where the identity signs (a hardware key, a locked keychain of its own, a
second Mac) and answered: "aktuell auf dem gleichen mac (siehe atticus)", as
Atticus has it: the identity in the login keychain of the signing Mac.

This ADR is a full successor: it restates every decision of
mac-key-handles-in-the-keychain that still holds, and replaces only where the
identity is kept, because once this ADR is accepted the old one is superseded as
a whole.

## Decision

Decided by the owner on 2026-11-20:

- **A key's handle is kept where only pledge's code signature can read it,
  in the keychain, never in a plain file.** It is in pledge's memory only
  while it signs or stores it, and is written nowhere else.
- **pledge on a Mac is signed with the owner's developer identity** (the
  Developer ID team Atticus is signed with), with identifiers of pledge's own
  for the reader, the key holders and the dialog process.
- **The three asking keys (shared, confirmed approval, delegation) are made
  with user presence**: Touch ID, or the login password where Touch ID is not
  possible or fails. No key is made with Touch ID only, and none is bound to
  the current set of fingers.

Decided by the owner on 2026-11-30:

- **For now the identity's private key lies in the login keychain of the
  owner's own Mac**, on which the owner also runs pledge. Another place (a
  hardware key, a keychain of its own that stays locked, a second Mac) is a
  later ADR.

Decided by the owner on 2026-11-24, after the keychain hand checks:

- **The handle is an item in the login keychain whose access list names the
  one program that made it** (way A). Not a permanent Secure Enclave key in
  the data-protection keychain under an access group (way B).

The hand checks of 2026-11-24 (commit 7f1680d, macOS 27.2.1): the program
that made an item reads it unasked; another program and Apple's `security`
tool get the keychain's password dialog and no handle; a rebuild under the
same identity reads unasked; after the delete nothing finds the item; a
program of the same team under another identifier gets the dialog too; a key
with presence whose handle lies in the keychain signs with Touch ID. Way B is
refused for a plain program with -34018: it needs an entitlement and a bundle
with a provisioning profile.

## Consequences

- Only the key holder program touches the keychain: it makes each item and
  is the only program on its access list.
- The keys that do not ask are protected by the item's access list: another
  program of the person meets the system's dialog and, denied, gets no handle.
  The person can still let it in at that dialog.
- The developer identity is the root of trust of the Mac side: a program signed
  with it and with pledge's identifier is pledge to the keychain, on **every**
  Mac that runs pledge, not only on the owner's.
- **What keeping it on the owner's Mac gives up: the identity is within reach of
  a program that runs as the owner.** With the identity such a program signs a
  program as pledge, and the access lists of the items let that one read the
  handles of the keys that do not ask, with no dialog. It can then give
  automatic approvals (a service takes one only below the top of every scale),
  sign in to the broker, and sign with a bound key, as the person of that Mac.
  With the asking keys it raises the prompt under a name and words it chooses; it
  still needs a touch or the password. The same holds on another person's Mac
  for a program that gets there.
- What stands in the way is the access list of the identity's own key: `codesign`
  has to ask the person for the keychain password before it uses the key, as
  long as "Always Allow" was not pressed for it and no partition list lets it
  pass unasked. If it passes unasked, nothing stands between a program of the
  owner and the identity. Both are the owner's to keep: this ADR sets no such
  setting and cannot see it.
- Apple can end the identity's validity, after the theft is noticed. Nothing in
  pledge notices it; the services' logs and the broker's show what was done.
- For the other persons nothing changes in how they install: they get a signed
  package or archive and hold no identity. They rest on the owner's Mac being
  clean.
- A build without the identity and the hardened runtime makes and uses no key.
- With user presence, a confirmed approval can be given by whoever is at the
  Mac and knows the login password; a touch is no longer the only way.
- Way A rests on two keychain calls deprecated since macOS 10.10; way B,
  with an entitlement and a bundle, is the way to move to if they are
  removed.
- How the keys are kept and what stands against each attack is
  [`doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md).
