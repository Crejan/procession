---
id: pact-signs-calls-in-process
title: pact signs calls in process, Ed25519 only, specified by equality with ssh-keygen
date: 2026-11-11
status: proposed
---

# pact signs calls in process, Ed25519 only, specified by equality with ssh-keygen

## Context

`pact` holds the agent's key in the sandbox and signs every call
(`doc/approvals.md`, section 10). Everything else in `p-act` writes and checks
SSHSIG through `ssh-keygen`. For `pact` that would mean a key file on disk or
an SSH agent socket in the sandbox, both of which put the key where the model
may reach it. The alternatives were `ssh-keygen -Y sign` over a key file, and
signing through a private SSH agent socket (untested).

## Decision

`pact` signs in process with `ring`, under three limits:

- The agent's key is Ed25519, always. `pact` refuses any other type, and the
  library's call verifiers refuse an agent certificate that certifies another
  type (`SignError::AgentKeyNotEd25519`).
- The in-process writer exists only in `pact`, behind its cargo feature, and
  writes only the namespace `call-v1@procession`: its public function takes a
  `Call`, not bytes. Everything else in `p-act` keeps signing through
  `ssh-keygen`.
- Its specification is a test: for the same key, certificate and message its
  armoured output is byte for byte what `ssh-keygen -Y sign` writes (Ed25519 is
  deterministic), and `ssh-keygen -Y verify` accepts it.

## Consequences

- The key lives in `pact`'s memory only; no key file and no agent socket in the
  sandbox.
- There are two SSHSIG writers in the repository. The equality test is what
  keeps the second one honest; a change to it that breaks equality is a fault in
  the change.
- An agent key of another type (P-256) is refused everywhere, also by the
  verifiers that p-age, p-ledge and p-robe use.
- `pact` cannot be asked to sign an approval or a clearance: the namespace is
  fixed in code.
