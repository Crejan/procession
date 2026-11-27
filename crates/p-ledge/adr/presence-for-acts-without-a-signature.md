---
id: presence-for-acts-without-a-signature
title: A presence check for an act that ends in no signature is asked by the key holder and is software; retiring an asking key needs its own signature
date: 2026-11-18
status: accepted
---

# A presence check for an act that ends in no signature is asked by the key holder and is software; retiring an asking key needs its own signature

## Context

Some answers of the person end in no signature: admitting a program generally
or lifting its block, the two ceilings of a delegation (they stay in pledge and
are not in the certificate), making a key and retiring one. Blocking a program
only narrows and asks nothing. No key can enforce a presence check for these.
A fifth key that signs rule changes would bind them to hardware, with a purpose
nobody outside pledge verifies.

## Decision

- On a Mac the presence check for such an act is the system's authentication
  call (`LAContext.evaluatePolicy`), made by the key holder on the reader's
  request with the words handed in, so that it is not the dialog process that
  says the person was there. pledge states that this check is enforced by its
  own code, not by a key.
- Retiring a key that asks requires a signature by that key over a fixed text
  first.
- No fifth key.

## Consequences

- A pledge reader that is taken over can fake these checks; it cannot fake a
  signature by an asking key.
- In the development form the same acts use the terminal's confirmation.
