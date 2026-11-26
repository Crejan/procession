---
id: control-sock-client-holds-no-decision
title: On control.sock the client holds no decision and no key of its own; what widens needs more than the socket
date: 2026-11-11
status: proposed
---

# On control.sock the client holds no decision and no key of its own; what widens needs more than the socket

## Context

`control.sock` is how `pledge keys`, `pledge programs`, `pledge agents` and,
later, the desktop app tell the running `pledge serve` what the person wants
(`SPEC.md` section 7). It carries no request, no approval and no signing
request. Any program that runs as the person can write to the socket, and in
the development form (keys in files) the socket checks only that the peer is
the person's user. Three questions had two answers each: where the presence
check is asked, where an agent's key pair is made, and whether "admit
generally" can be said over the socket alone.

## Decision

- **The presence check is asked by `pledge serve`**, on its own terminal in the
  development form (Touch ID in the hardware form), and the command waits for
  it. The command line prompts for nothing that decides. The other way (the
  command line asks and tells `serve`) would give a program that can write to
  the socket the same power as one that can type.
- **`agents.start` is answered over the socket with the bundle, private key
  included.** The agent's key is minted where the delegation key is, under the
  key holder's rules; the command line only writes the bytes it is given. The
  alternative, the command line making the key and sending only the public
  part, would put a private key under no rule of pledge's.
- **`programs.admit` with `generally` needs the person's yes in pledge's own
  dialog** (the key holder where it asks, else the terminal of
  `pledge serve`), and so does `programs.forget` of a blocked program; no
  name is typed on the command line. So a program that can only write to the
  socket cannot admit anything. In the hardware form the peer's code
  signature covers it as well.
- What only takes something away (`programs.block`, `agents.withdraw`) needs no
  more than the socket. What widens what a program or an agent may do has a
  check of its own (`doc/approvals.md`, R3).

## Consequences

- The development form protects nothing against a program that can type into
  the terminal of `pledge serve`; it says so at its start.
- `agents.start` is the one command whose reply holds a secret; a client must
  not log it.
- No command takes a path from the client and no reply carries one, nor text
  from outside: replies carry closed codes (`src/control.rs`, `Code`).
