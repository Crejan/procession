---
id: admit-generally-only-identified-code
title: On a Mac only Developer ID code with the hardened runtime, or an ad-hoc build by its hash, can be admitted generally
date: 2026-11-18
status: accepted
---

# On a Mac only Developer ID code with the hardened runtime, or an ad-hoc build by its hash, can be admitted generally

## Context

pledge knows a local program by its code signature (`SPEC.md` section 3), and
"admit generally" lets a program ask for the shared key from then on. What a
signature is worth differs by kind: a team and identifier under a Developer ID
with the hardened runtime name the same program across updates; Apple's own
tools (`/usr/bin/ssh`, `/usr/bin/git`) name a tool, never who uses it; signed
code without the hardened runtime can have code loaded into it by another
program of the person; an ad-hoc signature names one exact build; an unsigned
program or an interpreter says nothing about what it runs.

## Decision

"Admit generally" is offered only for Developer ID code with the hardened
runtime, and for an ad-hoc signed build by its hash, which lasts until the
binary changes. Apple's tools count only as a lower link of a chain whose upper
link qualifies. Every other program gets only the two "once" answers.

## Consequences

- Homebrew's tools and scripts are asked about each time, or after every
  upgrade for an ad-hoc build admitted by its hash.
- A bound key can be made only for a program that qualifies: p-reserve ships
  signed with the hardened runtime before it gets one.
