---
id: admin-verbs-speak-to-the-running-broker
title: The administrator's verbs speak to the running broker over admin.sock, one command per connection
date: 2026-11-18
status: accepted
---

# The administrator's verbs speak to the running broker over admin.sock, one command per connection

## Context

`page block`, `page unblock`, `page withdraw` and `page status` must obey the
rule for a register that cannot be written: a restricting verb takes effect
in memory at once and says whether it is stored; a permitting one is refused
while the register cannot be written. That rule lives in the running broker,
which owns the register, the connected pledges and the held requests. A verb
that edited `register.json` itself would repeat the rule, would not reach the
memory of the running broker (a block would take effect at the next restart),
and would race the broker's own writes. A TCP command channel and a socket in
`/run/page/` were the alternatives; the state directory is private already and
the broker is the only writer there.

## Decision

- The verbs are clients of the running broker. They speak to it over a Unix
  stream socket `admin.sock` in the state directory and never touch
  `register.json`. They find it through the broker's configuration file; there
  is no second configuration.
- One command per connection: one JSON line in, one JSON line out, then the
  broker closes. A verb never holds the broker's attention; a monitor that
  polls `status` connects each time.
- Answers are closed codes. A restricting command is `done` with `stored` and,
  when not stored, a reason from a closed list; the operating system's text
  goes to the broker's standard error, never into the answer.
- The administrator is trusted and told: an unknown person, key or delegation
  is a refusal (`unknown-person`, `unknown-key`, `unknown-delegation`), so that
  a typo does not "block" nothing. A pledge, by contrast, is answered alike for
  unknown and foreign.
- Who may connect is read from the kernel per connection; a peer whose
  credentials cannot be read is dropped and told nothing.

## Consequences

- An administrator needs a running broker: with none, a verb exits "no broker
  answers" and nothing is blocked. A block is in force the moment the verb
  returns, also when it could not be stored.
- The verbs' output and exit codes are a contract of their own, one meaning per
  code (`crates/p-age/SPEC.md`).
- Who may use the socket is one rule in one place; widening it to a group of
  administrators is a setting of the broker (`administrators_group`), not a
  change of the channel.
- A list of delegations (`page delegations`) is a further command of the same
  shape.
- Blocking a key needs to know whose key it is, so the site file holds each
  person's four keys.
