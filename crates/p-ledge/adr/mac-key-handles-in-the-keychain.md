---
id: mac-key-handles-in-the-keychain
title: On a Mac, key handles live in the keychain, readable only by pledge signed with the owner's developer identity; the asking keys use user presence
date: 2026-11-20
status: superseded
superseded-by: mac-key-handles-and-the-identity-on-the-same-mac
---

# On a Mac, key handles live in the keychain, readable only by pledge signed with the owner's developer identity; the asking keys use user presence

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

## Decision

Decided by the owner on 2026-11-20:

- **A key's handle is kept where only pledge's code signature can read it,
  in the keychain, never in a plain file.** It is in pledge's memory only
  while it signs or stores it, and is written nowhere else.
- **pledge on a Mac is signed with the owner's developer identity** (his
  Developer ID team, the one Atticus is signed with), with identifiers of
  pledge's own for the reader, the key holders and the dialog process.
- **The three asking keys (shared, confirmed approval, delegation) are made
  with user presence**: Touch ID, or the login password where Touch ID is not
  possible or fails. No key is made with Touch ID only, and none is bound to
  the current set of fingers.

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
  with it is pledge to the keychain. It is kept where releases are built, not
  on the person's Mac.
- A build without the identity and the hardened runtime makes and uses no key.
- With user presence, a confirmed approval can be given by whoever is at the
  Mac and knows the login password; a touch is no longer the only way.
- Way A rests on two keychain calls deprecated since macOS 10.10; way B,
  with an entitlement and a bundle, is the way to move to if they are
  removed.
- How the keys are kept and what stands against each attack is
  [`doc/keys-on-a-mac.md`](../doc/keys-on-a-mac.md).
