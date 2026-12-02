---
id: mac-holder-tags-its-own-keys
title: The key holder on a Mac tells its own keys from planted ones by a tag made with a secret of its own
date: 2026-12-01
status: accepted
---

# The key holder on a Mac tells its own keys from planted ones by a tag made with a secret of its own

## Context

The key holder keeps each key as items of the login keychain whose access list
names the holder and nobody else
([`mac-key-handles-and-the-identity-on-the-same-mac`](mac-key-handles-and-the-identity-on-the-same-mac.md)).
The first signed run (2026-12-01) showed what that list does not do: another
program of the person's account deletes such an item and puts its own in its
place, both without a prompt. Reading is what the list refuses. So a program
could plant a whole key of its own making, in items the holder can read, before
an enrolment, and the site would hold that key as the person's. The question
put to the operator was whether the holder must be able to tell its own keys
from planted ones, or whether that is left to what the site knows.

## Decision

Decided by the operator on 2026-12-01: the key holder must be able to tell its
own keys from planted ones.

- The holder keeps **one secret of its own**: random bytes from the system, in
  a keychain item with the same access list as the handles. It is made when the
  first key is made, held in memory only while a call uses it, never printed
  and never written anywhere else.
- **Every key the holder makes carries a tag** made with that secret
  (HMAC-SHA-256) over what makes the key what it is: its description (public
  key, meta, protection, purpose) and its handle. The tag lies with the key's
  items.
- **An item without a good tag is no key.** The tag is checked at every list
  and again at every use. A whole planted key is not listed and never used. A
  key of the holder's own whose handle or description was replaced is listed as
  ended, as one whose handle was deleted.
- **A missing or unreadable secret ends every key.** The holder tags only what
  it makes, in the call that makes it, and never tags again. A new secret comes
  only together with a new key, where there is none; an item in the secret's
  place that cannot be read or is no secret is never used and never replaced.
- **No migration**: keys from before the tags are no keys.

## Consequences

- Another program can still end keys by deleting items, and every key at once
  by deleting the secret: new keys and a new enrolment. The access list and the
  tag keep a key from being used or forged, not from being destroyed.
- The tag binds a key to the secret, not to the holder. A program that puts a
  secret of its own making where the holder has none yet, or in the place of
  the holder's (which ends every key the holder had), knows that secret, and
  nothing in the keychain tells it from the holder's own. Against that the tag
  does nothing; an enrolment has to take only the public keys the holder
  returned when it made them, never a key it merely lists.
- An item in a handle's place that the holder cannot read ends the key, where
  it was a failed signature before: the key holder protocol's page says so.
- Listing reads every handle to check its tag, and uses nothing of it.
- The holder for keys in files is unchanged: its keys are files of the
  person's account, which this does not protect.
