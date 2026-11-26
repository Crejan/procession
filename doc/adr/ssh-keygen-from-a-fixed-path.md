---
id: ssh-keygen-from-a-fixed-path
title: ssh-keygen is started from one fixed path, with trusted ownership, a cleared environment and a minimum version
date: 2026-11-18
status: proposed
---

# ssh-keygen is started from one fixed path, with trusted ownership, a cleared environment and a minimum version

## Context

Every signature in the system is verified by `ssh-keygen`, and p-robe's setup
starts it as root. It was taken from `PATH` with the inherited environment,
in several places, and its version was checked nowhere. A program from a
directory someone else can write, or an environment that points it at another
configuration or agent socket, decides what verifies.

## Decision

One place starts `ssh-keygen`: `p_act::keygen`.

- The path is fixed (`KEYGEN_PATH`); `PATH` is not looked at. The program and
  every directory above it, after links are resolved, are owned by root and
  not writable by group or others; a sticky directory is accepted when what is
  under it is not writable by others.
- The environment is cleared and given only a fixed `PATH`, the C locale and
  the two variables that make a passphrase prompt fail. Only
  `Keygen::command_with_agent` adds `SSH_AUTH_SOCK`, for a socket the caller
  names.
- The version is read once from the `ssh` beside it and must be at least
  `MIN_VERSION` (the designer's floor).
- Text is parsed to decide only where parsing can refuse and never accept; the
  exit status decides otherwise.

## Consequences

- p-age, p-ledge and p-robe start `ssh-keygen` through `p_act::keygen`.
  `pledge serve` calls `Keygen::system()` at start and does not start with a
  refused program; the broker names it in `page status` and probe in `sys
  kit`.
- A machine without the program at the fixed path, with an older OpenSSH, or
  with a writable directory on the way, refuses every signature operation. A
  Homebrew `ssh-keygen` earlier in `PATH` is ignored; a system without the fixed
  path (NixOS) is refused until a second path is decided.
- A replaced program can still say yes; the fixed path and the ownership test
  narrow that to somebody who is root.
- Tests may run `ssh-keygen` directly.
