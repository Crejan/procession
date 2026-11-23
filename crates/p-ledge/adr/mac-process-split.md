---
id: mac-process-split
title: On a Mac pledge runs a reader, two key holders and a dialog process of its own
date: 2026-11-18
status: proposed
---

# On a Mac pledge runs a reader, two key holders and a dialog process of its own

## Context

`SPEC.md` section 7 keeps the process that holds keys apart from the one that
parses, and section 8 leaves open whether the Mac part is linked in or is the
key holder. With hardware keys a signature with an asking key can wait minutes
for the person; the key holder answers one call at a time, so an automatic
approval or a bound key's backup login would wait behind a prompt. A request
must also be shown with no app open, by something that holds no key and decides
nothing. The candidates to show it were the key holder (a parser near the keys),
a dialog process of pledge's own, and the desktop app.

## Decision

- **The key holder is a separate program** speaking the holder's existing
  format, in Swift on a Mac; the Rust build needs no Apple toolchain.
- **Two key holders**: one for the keys with a presence check, one for the keys
  without. The format stays one call at a time; the holder that waits for
  touches is never the one an automatic approval or a backup waits for, and the
  one without presence needs no window session.
- **The dialog for a request is a small program in pledge's bundle**, started by
  `pledge serve` and speaking to it over one pipe: it receives what to show and
  can answer only "declined" or "closed". It holds no key, decides nothing, has
  no connection to `control.sock`, no network and no state.
- The desktop app may show the same question as a second place, read only; the
  answer never depends on it.
- Until the dialog program exists, a Mac with hardware keys runs with the
  terminal dialogs, for the owner only.

## Consequences

- A dialog process that is taken over can lie on the screen, decline, and learn
  what it is shown; it cannot sign, cause a signature without a touch, change
  what is signed, or write the record. The prompt's words come from the reader
  through the key holder, not through it.
- A reader that is taken over still chooses the bytes and every word shown; with
  hardware keys it needs one touch per confirmed approval and per delegation.
- The person sees two program names for one act (the dialog and the prompt of
  the key holder); the key holder is named so that it reads as pledge.
- `control.sock` sends a question's contents only to a peer it has identified by
  code signature, since the app may show them.
